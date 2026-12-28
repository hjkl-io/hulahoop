//! Approve, Request changes, Merge and Delete branch answer from what was
//! read before GitHub's write, and every action shares one HTTP client.
//! Each test clears the fake's request log after its setup.

use super::*;
use std::collections::HashSet;

const ONE: &str = "/repos/acme/widgets/pulls/1";

fn clear(world: &World) {
    world.fake.lock().unwrap().requests.clear();
}

fn asked(world: &World) -> Vec<Asked> {
    world.fake.lock().unwrap().requests.clone()
}

fn count(requests: &[Asked], method: &str, path: &str) -> usize {
    requests
        .iter()
        .filter(|r| r.method == method && r.path == path)
        .count()
}

fn last(requests: &[Asked]) -> (String, String) {
    let last = requests.last().expect("no request reached the fake GitHub");
    (last.method.clone(), last.path.clone())
}

/// The six gate fields and the review state, to compare two answers.
type GateView = (
    bool,
    Option<String>,
    bool,
    Option<String>,
    bool,
    Option<String>,
    ReviewState,
);

fn gate_of(detail: &PullRequestDetail) -> GateView {
    (
        detail.can_review,
        detail.review_blocked_reason.clone(),
        detail.can_approve,
        detail.approve_blocked_reason.clone(),
        detail.can_merge,
        detail.merge_blocked_reason.clone(),
        detail.pull_request.review_state,
    )
}

/// A pull request by an agent, open and unreviewed, with the token set and a
/// line comment waiting to go with the review.
async fn reviewable() -> World {
    let world = world().await;
    world.fake.lock().unwrap().pulls = vec![pull_json(1, "hulahoop-dev[bot]", "sha1")];
    world.engine.set_github_token(GOOD).await.unwrap();
    world
        .engine
        .add_pull_request_comment(
            world.repo,
            1,
            "src/lib.rs",
            2,
            DiffSide::Right,
            "rename this",
        )
        .await
        .unwrap();
    world
}

/// Done-when 1 to 3: the review is the last request, and the answer is the
/// detail read before it, with the review in it and the gate worked out again.
async fn review_answers_without_a_read(
    world: &World,
    event: ReviewEvent,
    state: &str,
) -> PullRequestDetail {
    clear(world);
    let detail = world
        .engine
        .review_pull_request(world.repo, 1, event, Some("Please fix"))
        .await
        .unwrap();

    let requests = asked(world);
    let reviews = "/repos/acme/widgets/pulls/1/reviews";
    assert_eq!(count(&requests, "POST", reviews), 1, "{requests:#?}");
    assert_eq!(
        last(&requests),
        ("POST".to_string(), reviews.to_string()),
        "a request followed the review: {requests:#?}"
    );

    assert!(
        detail
            .reviews
            .iter()
            .any(|review| review.author_login == ME && review.state == state),
        "the new review is not in the answer: {:?}",
        detail.reviews
    );
    let sent = detail
        .comments
        .iter()
        .find(|comment| comment.body == "rename this")
        .expect("the sent line comment is missing from the answer");
    assert!(!sent.pending, "a sent comment still reads as pending");
    assert!(!sent.only_in_hulahoop);

    let after = world
        .engine
        .pull_request_detail(world.repo, 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(gate_of(&detail), gate_of(&after));
    detail
}

#[tokio::test]
async fn an_approval_answers_from_the_read_before_it() {
    let world = reviewable().await;
    let detail = review_answers_without_a_read(&world, ReviewEvent::Approve, "APPROVED").await;
    assert_eq!(detail.pull_request.review_state, ReviewState::Approved);
    assert!(
        detail.can_merge,
        "the approval opens the gate: {:?}",
        detail.merge_blocked_reason
    );
}

#[tokio::test]
async fn a_change_request_answers_from_the_read_before_it_and_reopens_the_task() {
    let world = reviewable().await;
    let issue = world.task("in_review", 1).await;
    let detail =
        review_answers_without_a_read(&world, ReviewEvent::RequestChanges, "CHANGES_REQUESTED")
            .await;
    assert_eq!(
        detail.pull_request.review_state,
        ReviewState::ChangesRequested
    );
    assert_eq!(world.status_of(issue).await, "in_progress");
    let note: String = sqlx::query_scalar(
        "select body from comments where issue_id = ? and author_type = 'human' order by created_at desc limit 1",
    )
    .bind(issue)
    .fetch_one(&world.engine.db.pool)
    .await
    .unwrap();
    assert!(
        note.contains("Please fix") && note.contains("rename this"),
        "{note}"
    );
}

/// Done-when 4.
#[tokio::test]
async fn a_merge_answers_from_github_s_answer_to_it() {
    let world = world().await;
    world.fake.lock().unwrap().pulls = vec![
        pull_json(1, "hulahoop-dev[bot]", "sha1"),
        pull_json(2, "octo", "sha2"),
    ];
    world.approve(1);
    let issue = world.task("in_review", 1).await;
    world.engine.set_github_token(GOOD).await.unwrap();
    world.engine.sync_pull_requests(None).await.unwrap();
    clear(&world);

    let merged = world
        .engine
        .merge_pull_request(world.repo, 1, MergeMethod::Squash, Some("sha1"))
        .await
        .unwrap();

    let requests = asked(&world);
    assert_eq!(
        last(&requests),
        ("PUT".to_string(), format!("{ONE}/merge")),
        "a request followed the merge: {requests:#?}"
    );
    assert_eq!(count(&requests, "GET", ONE), 1, "{requests:#?}");
    assert!(merged.merged);
    assert_eq!(merged.review_state, ReviewState::Merged);
    let task = IssueService::new(&world.engine.db)
        .get(issue)
        .await
        .unwrap();
    assert_eq!(task.status, "done");
    assert_eq!(
        task.merge_revision.as_deref(),
        Some("feedfacecafe0123456789")
    );
    let other = PullRequestService::new(&world.engine.db)
        .find(world.repo, 2)
        .await
        .unwrap()
        .unwrap();
    assert!(
        other.conflict_check_since.is_some(),
        "the other open pull request's conflict check was not opened"
    );
}

/// A merged pull request whose branch `hul-1` is still on GitHub, with the
/// token set.
async fn merged_with_branch() -> World {
    let world = world().await;
    let mut pull = pull_json(1, "hulahoop-dev[bot]", "sha1");
    pull["state"] = json!("closed");
    pull["merged"] = json!(true);
    pull["merged_at"] = json!("2026-01-03T00:00:00Z");
    pull["closed_at"] = json!("2026-01-03T00:00:00Z");
    pull["merge_commit_sha"] = json!("feedfacecafe0123456789");
    {
        let mut fake = world.fake.lock().unwrap();
        fake.pulls = vec![pull];
        fake.branches = vec!["hul-1".into()];
    }
    world.engine.set_github_token(GOOD).await.unwrap();
    world
}

/// One read of the pull request, one delete, and nothing after it.
async fn delete_once(world: &World) -> PullRequestDetail {
    clear(world);
    let detail = world
        .engine
        .delete_pull_request_branch(world.repo, 1)
        .await
        .unwrap();
    let requests = asked(world);
    let branch = "/repos/acme/widgets/git/refs/heads/hul-1";
    assert_eq!(count(&requests, "GET", ONE), 1, "{requests:#?}");
    assert_eq!(count(&requests, "DELETE", branch), 1, "{requests:#?}");
    assert_eq!(
        last(&requests),
        ("DELETE".to_string(), branch.to_string()),
        "a request followed the delete: {requests:#?}"
    );
    assert!(
        !requests.iter().any(|r| r.path.contains("/git/ref/heads/")),
        "the branch was looked up: {requests:#?}"
    );
    assert!(!detail.can_delete_branch);
    assert!(!detail.files.is_empty(), "the answer lost its files");
    detail
}

/// Done-when 6.
#[tokio::test]
async fn deleting_a_branch_asks_github_once_and_a_gone_branch_is_deleted() {
    let world = merged_with_branch().await;
    let first = delete_once(&world).await;
    assert!(world.fake.lock().unwrap().branches.is_empty());

    // GitHub says the branch is already gone: the same answer, no error.
    let again = delete_once(&world).await;
    assert_eq!(gate_of(&first), gate_of(&again));
    assert_eq!(first.files, again.files);
}

/// Done-when 7.
#[tokio::test]
async fn deleting_a_branch_is_refused_unmerged_or_from_a_fork() {
    let world = world().await;
    let mut fork = pull_json(2, "stranger", "sha2");
    fork["head"]["repo"] = json!({ "full_name": "stranger/widgets" });
    fork["state"] = json!("closed");
    fork["merged"] = json!(true);
    fork["merged_at"] = json!("2026-01-03T00:00:00Z");
    {
        let mut fake = world.fake.lock().unwrap();
        fake.pulls = vec![pull_json(1, "hulahoop-dev[bot]", "sha1"), fork];
        fake.branches = vec!["hul-1".into(), "hul-2".into()];
    }
    world.engine.set_github_token(GOOD).await.unwrap();
    clear(&world);

    let refusal = |number| {
        let engine = world.engine.clone();
        let repo = world.repo;
        async move {
            engine
                .delete_pull_request_branch(repo, number)
                .await
                .unwrap_err()
                .to_string()
        }
    };
    assert_eq!(
        refusal(1).await,
        "#1 is not merged; its branch stays until it is"
    );
    assert_eq!(
        refusal(2).await,
        "#2 comes from another repository, so its branch is not yours to delete"
    );
    let requests = asked(&world);
    assert!(
        !requests.iter().any(|r| r.method == "DELETE"),
        "{requests:#?}"
    );
    assert_eq!(world.fake.lock().unwrap().branches.len(), 2);
}

/// Done-when 8: the repository settings are held back, and the behind-by
/// comparison is still asked while they are.
#[tokio::test]
async fn the_comparison_is_asked_beside_the_other_reads() {
    let world = world().await;
    world.fake.lock().unwrap().pulls = vec![pull_json(1, "octo", "sha1")];
    world.engine.set_github_token(GOOD).await.unwrap();
    let release = Arc::new(Notify::new());
    {
        let mut fake = world.fake.lock().unwrap();
        fake.requests.clear();
        fake.hold = Some(("/repos/acme/widgets".to_string(), release.clone()));
    }

    let engine = world.engine.clone();
    let repo = world.repo;
    let detail = tokio::spawn(async move { engine.pull_request_detail(repo, 1).await });
    let mut compared = false;
    for _ in 0..500 {
        if asked(&world).iter().any(|r| r.path.contains("/compare/")) {
            compared = true;
            break;
        }
        time::sleep(Duration::from_millis(10)).await;
    }
    world.fake.lock().unwrap().hold = None;
    release.notify_one();
    let detail = time::timeout(Duration::from_secs(10), detail)
        .await
        .expect("the detail never answered once the hold was let go")
        .unwrap();
    assert!(
        compared,
        "the comparison waited for the four reads: {:#?}",
        asked(&world)
    );
    assert!(detail.unwrap().is_some());
}

/// Done-when 9: a second action reuses the connections of the first.
#[tokio::test]
async fn two_actions_in_a_row_share_their_connections() {
    let world = world().await;
    world.fake.lock().unwrap().pulls = vec![pull_json(1, "hulahoop-dev[bot]", "sha1")];
    world.engine.set_github_token(GOOD).await.unwrap();
    clear(&world);

    world
        .engine
        .review_pull_request(world.repo, 1, ReviewEvent::Approve, None)
        .await
        .unwrap();
    let seen: HashSet<SocketAddr> = asked(&world).iter().map(|r| r.peer).collect();
    clear(&world);
    world
        .engine
        .merge_pull_request(world.repo, 1, MergeMethod::Squash, Some("sha1"))
        .await
        .unwrap();

    let requests = asked(&world);
    assert!(!requests.is_empty());
    let new: Vec<&Asked> = requests
        .iter()
        .filter(|r| !seen.contains(&r.peer))
        .collect();
    assert!(
        new.is_empty(),
        "the merge opened connections of its own (approve used {seen:?}): {new:#?}"
    );
}
