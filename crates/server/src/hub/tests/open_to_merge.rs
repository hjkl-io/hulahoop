//! One task from its first published head to its merge, on a hub that can
//! neither ask for a reviewer nor say what a check found line by line. The
//! test plays the runner and the person; GitHub must hear nothing of it.

use super::memory::{BOT, GRANT, ME, MERGE, REFUSED, REPO_TOKEN, TOKEN};
use super::memory_world::{memory_world, MemoryWorld};
use crate::api::build_job_spec;
use crate::engine::{record_turn_result, RunCompletion};
use crate::hub::MergeHow;
use crate::model::RunnerJob;
use crate::pulls::{MergeMethod, PullRequest, PullRequestFilter, ReviewEvent, ReviewState};
use crate::services::{CommentService, RepoService, RunService, RunnerJobService};
use serde_json::{from_str, from_value, json, Value};
use uuid::Uuid;

#[tokio::test]
async fn a_hub_with_neither_optional_capability_takes_a_task_from_open_to_merge() {
    let world = memory_world().await;

    let job = publish_and_approve(&world).await;
    open_and_sync(&world, &job).await;
    fail_a_check_and_ask_for_changes(&world).await;
    rework_on_the_same_number(&world).await;
    pass_approve_and_merge(&world).await;

    let calls = world.hub.calls();
    for lacking in REFUSED {
        assert!(!calls.contains(&lacking), "`{lacking}` was called");
    }
    let tokens = world.hub.tokens();
    assert!(
        tokens
            .iter()
            .all(|used| used == TOKEN || used == REPO_TOKEN),
        "{tokens:?}"
    );
    let asked = world.github.lock().unwrap().requests.clone();
    assert!(asked.is_empty(), "GitHub was asked: {asked:#?}");
}

/// Step 1: the approved head queues the job that opens the pull request, and
/// its spec names the hub and carries the grant of the login there.
async fn publish_and_approve(world: &MemoryWorld) -> RunnerJob {
    turn(world, world.developer, "done", Some("sha1")).await;
    turn(world, world.reviewer, "approved", None).await;
    assert_eq!(world.task().await.status, "in_review");

    let (job, spec) = claim(world, "open_pr").await;
    assert_eq!(spec["pull_request"]["head_revision"], "sha1");
    assert_eq!(spec["pull_request"]["number"], Value::Null);
    let more = RunnerJobService::new(&world.engine.db)
        .claim(false)
        .await
        .unwrap();
    assert!(more.is_none(), "one job was expected: {more:?}");
    job
}

/// Step 2: the pull request is listed as Hulahoop's own, with the actions of
/// a person whose token is for this hub, and is the task's once the job ends.
async fn open_and_sync(world: &MemoryWorld, job: &RunnerJob) {
    world.hub.open(1, "sha1", BOT);
    world.hub.open(2, "other", ME);
    world.engine.sync_pull_requests(None).await.unwrap();
    // No task has the pull request yet, so only the login of Hulahoop on the
    // memory hub tells that it is an agent's.
    let pull = listed(world, 1).await;
    assert_eq!(pull.issue_id, None);
    assert!(pull.by_agent, "the hub's own bot login was not used");
    assert_eq!(pull.upkeep_blocked_reason, None);
    let mine: Vec<i64> = world
        .engine
        .pull_requests(PullRequestFilter::Mine)
        .await
        .unwrap()
        .iter()
        .map(|pull| pull.number)
        .collect();
    assert_eq!(mine, [2], "the person's login on the memory hub");

    complete(world, job, opened(job)).await;
    world.engine.sync_pull_requests(None).await.unwrap();

    assert_eq!(world.task().await.pr_number, Some(1));
    let pull = listed(world, 1).await;
    assert_eq!(pull.issue_id, Some(world.issue));
    assert_eq!(pull.head_sha, "sha1");
    let problems = world.engine.pull_request_sync_problems().await.unwrap();
    assert!(problems.is_empty(), "{problems:?}");
}

/// Step 3: the hub holds the change request, the task is back in progress,
/// and its agent is told of the failing check without line notes.
async fn fail_a_check_and_ask_for_changes(world: &MemoryWorld) {
    world.hub.set_check(1, "lint", "failure");
    world
        .engine
        .review_pull_request(
            world.repo,
            1,
            ReviewEvent::RequestChanges,
            Some("Please fix"),
        )
        .await
        .unwrap();

    let reviews = world.hub.reviews_of(1);
    let [review] = reviews.as_slice() else {
        panic!("one review was sent: {reviews:?}");
    };
    assert_eq!(review.state, "CHANGES_REQUESTED");
    assert_eq!(review.author, ME);
    assert_eq!(review.body.as_deref(), Some("Please fix"));
    assert_eq!(world.task().await.status, "in_progress");

    let feedback = world
        .engine
        .pull_request_feedback(world.repo, 1)
        .await
        .unwrap()
        .expect("the failing check is something to fix");
    let [check] = feedback.checks.as_slice() else {
        panic!("one check failed: {:?}", feedback.checks);
    };
    assert_eq!(check.name, "lint");
    assert_eq!(check.conclusion, "failure");
    assert!(check.annotations.is_empty(), "{:?}", check.annotations);
    assert!(world.hub.probes().contains(&"check_details"));
}

/// Step 4: the rework is pushed to the same pull request. The server finds
/// that the hub cannot ask for a review again, and leaves it at that.
async fn rework_on_the_same_number(world: &MemoryWorld) {
    turn(world, world.developer, "done", Some("sha2")).await;
    turn(world, world.reviewer, "approved", None).await;
    assert_eq!(world.task().await.status, "in_review");

    let (job, spec) = claim(world, "open_pr").await;
    assert_eq!(spec["pull_request"]["number"], 1);
    assert_eq!(spec["pull_request"]["head_revision"], "sha2");

    world.hub.push(1, "sha2");
    assert!(!world.hub.probes().contains(&"reviewer_requests"));
    let before = world.hub.calls();
    complete(world, &job, opened(&job)).await;
    assert!(
        world.hub.probes().contains(&"reviewer_requests"),
        "the server never got as far as asking for a review again"
    );
    assert_eq!(world.hub.calls(), before, "the hub was called on the way");

    // The reviewer's verdict is posted beside it, by the runner.
    let (review, spec) = claim(world, "review_pr").await;
    assert_eq!(spec["pull_request"]["number"], 1);
    complete(world, &review, json!({})).await;

    let said = CommentService::new(&world.engine.db)
        .thread(world.issue, false)
        .await
        .unwrap();
    let failed = said
        .iter()
        .find(|c| c.author_type == "server" && c.body.contains("could not"));
    assert!(failed.is_none(), "{failed:?}");
    let opened = said
        .iter()
        .filter(|c| c.body.starts_with("Opened pull request #1"))
        .count();
    assert_eq!(opened, 1, "a rework is not a new pull request");
}

/// Step 5: with the check passing and the person's approval the merge goes
/// through, and the task closes with the hub's merge commit.
async fn pass_approve_and_merge(world: &MemoryWorld) {
    world.hub.set_check(1, "lint", "success");
    world
        .engine
        .review_pull_request(world.repo, 1, ReviewEvent::Approve, None)
        .await
        .unwrap();
    let merged = world
        .engine
        .merge_pull_request(world.repo, 1, MergeMethod::Squash, Some("sha2"))
        .await
        .unwrap();

    assert!(merged.merged);
    assert_eq!(merged.review_state, ReviewState::Merged);
    assert_eq!(merged.upkeep_blocked_reason, None);
    assert_eq!(
        world.hub.merges(),
        [(1, MergeHow::Squash, "sha2".to_string())]
    );
    let task = world.task().await;
    assert_eq!(task.status, "done");
    assert_eq!(task.merge_revision.as_deref(), Some(MERGE));
    let repo = RepoService::new(&world.engine.db)
        .get(world.repo)
        .await
        .unwrap();
    assert_eq!(repo.base_revision.as_deref(), Some(MERGE));
}

/// Plays the runner for the turn that is queued, which must be `agent`'s.
async fn turn(world: &MemoryWorld, agent: Uuid, verdict: &str, commit: Option<&str>) {
    let runs = RunService::new(&world.engine.db);
    let run = runs
        .live_on(world.issue)
        .await
        .unwrap()
        .expect("no turn is queued");
    assert_eq!(run.agent_id, agent, "another agent's turn is queued");
    assert!(runs.claim(run.id, "test").await.unwrap());
    record_turn_result(&world.engine, run.id, Some(verdict), None).await;
    let completion: RunCompletion = from_value(json!({
        "status": "succeeded",
        "body": "Widened the widget.",
        "commit": commit,
    }))
    .unwrap();
    world.engine.complete_run(run.id, completion).await.unwrap();
}

/// Claims the next job, which must be a `kind`, with the spec a runner gets.
/// Every job here acts on the hub, so each spec names it and has the grant.
async fn claim(world: &MemoryWorld, kind: &str) -> (RunnerJob, Value) {
    let job = RunnerJobService::new(&world.engine.db)
        .claim(false)
        .await
        .unwrap()
        .unwrap_or_else(|| panic!("no `{kind}` job is queued"));
    assert_eq!(job.kind, kind);
    let spec = build_job_spec(&world.engine, &job).await.unwrap();
    assert_eq!(spec["hub"], "memory", "{kind}");
    assert_eq!(spec["pull_request"]["app_token"], GRANT, "{kind}");
    (job, spec)
}

/// What a runner reports for an `open_pr` job that ended on number 1.
fn opened(job: &RunnerJob) -> Value {
    let payload: Value = from_str(&job.payload).unwrap();
    json!({
        "pr_number": 1,
        "pr_url": "memory://acme/widgets/pull/1",
        "pr_branch": "widen",
        "run_id": payload["run_id"],
    })
}

async fn complete(world: &MemoryWorld, job: &RunnerJob, result: Value) {
    world
        .engine
        .complete_job(job.id, result, None)
        .await
        .unwrap();
}

/// The open pull request `number`, as the app lists it.
async fn listed(world: &MemoryWorld, number: i64) -> PullRequest {
    let pulls = world
        .engine
        .pull_requests(PullRequestFilter::Open)
        .await
        .unwrap();
    pulls
        .into_iter()
        .find(|pull| pull.number == number)
        .unwrap_or_else(|| panic!("#{number} is not listed"))
}
