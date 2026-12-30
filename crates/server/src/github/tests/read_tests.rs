//! GitHub's pull request and review JSON read into the hub's shapes. The
//! defaults here are the ones `pulls/` applied when it read the JSON itself.

use super::read::{pull_of, review_of};
use super::Github;
use crate::hub::{ConflictCheck, HubPull, HubReview, HubUser};
use axum::extract::Path as UrlPath;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::net::TcpListener;

fn whole_pull() -> Value {
    json!({
        "number": 7,
        "title": "Add the thing",
        "html_url": "https://github.com/acme/widgets/pull/7",
        "body": "Why it is needed.",
        "state": "open",
        "draft": true,
        "merged": false,
        "merged_at": null,
        "closed_at": null,
        "created_at": "2026-12-01T10:00:00Z",
        "updated_at": "2026-12-02T11:30:00Z",
        "merge_commit_sha": "abc1234def",
        "user": {"login": "ada", "avatar_url": "https://avatars/ada", "type": "User"},
        "head": {"ref": "hul-1-thing", "sha": "f00d", "repo": {"full_name": "ada/widgets"}},
        "base": {"ref": "main"},
        "additions": 12,
        "deletions": 3,
        "changed_files": 2,
        "mergeable": true,
        "requested_reviewers": [{"login": "bob"}, {"id": 4}, {"login": "cy"}]
    })
}

#[test]
fn a_whole_pull_request_reads_every_field() {
    assert_eq!(
        pull_of(&whole_pull()),
        HubPull {
            number: 7,
            title: "Add the thing".into(),
            url: "https://github.com/acme/widgets/pull/7".into(),
            body: Some("Why it is needed.".into()),
            state: "open".into(),
            draft: true,
            merged: false,
            merged_at: None,
            closed_at: None,
            created_at: Some("2026-12-01T10:00:00Z".into()),
            updated_at: Some("2026-12-02T11:30:00Z".into()),
            merge_commit_sha: Some("abc1234def".into()),
            author: HubUser {
                login: "ada".into(),
                avatar_url: Some("https://avatars/ada".into()),
                bot: false,
            },
            head_ref: "hul-1-thing".into(),
            head_sha: "f00d".into(),
            head_repo: Some("ada/widgets".into()),
            base_ref: "main".into(),
            additions: Some(12),
            deletions: Some(3),
            changed_files: Some(2),
            conflicts: ConflictCheck::Clean,
            requested_reviewers: vec!["bob".into(), "cy".into()],
        }
    );
}

#[test]
fn a_listing_entry_has_not_been_asked_about_conflicts_or_line_counts() {
    let mut listed = whole_pull();
    let fields = listed.as_object_mut().unwrap();
    for key in ["mergeable", "additions", "deletions", "changed_files"] {
        fields.remove(key);
    }
    let pull = pull_of(&listed);
    assert_eq!(pull.conflicts, ConflictCheck::NotAsked);
    assert_eq!(pull.additions, None);
    assert_eq!(pull.deletions, None);
    assert_eq!(pull.changed_files, None);
}

#[test]
fn mergeable_null_is_pending_and_false_is_conflicting() {
    let mut pull = whole_pull();
    pull["mergeable"] = Value::Null;
    assert_eq!(pull_of(&pull).conflicts, ConflictCheck::Pending);
    pull["mergeable"] = json!(false);
    assert_eq!(pull_of(&pull).conflicts, ConflictCheck::Conflicting);
    pull["mergeable"] = json!(true);
    assert_eq!(pull_of(&pull).conflicts, ConflictCheck::Clean);
}

#[test]
fn a_merged_at_alone_makes_the_pull_request_merged() {
    let mut pull = whole_pull();
    pull.as_object_mut().unwrap().remove("merged");
    pull["merged_at"] = json!("2026-12-03T09:00:00Z");
    let read = pull_of(&pull);
    assert!(read.merged);
    assert_eq!(read.merged_at.as_deref(), Some("2026-12-03T09:00:00Z"));
}

#[test]
fn the_merged_flag_alone_makes_the_pull_request_merged() {
    let mut pull = whole_pull();
    pull["merged"] = json!(true);
    assert!(pull_of(&pull).merged);
}

#[test]
fn a_bot_author_is_marked_and_an_empty_avatar_is_none() {
    let mut pull = whole_pull();
    pull["user"] = json!({"login": "dependabot[bot]", "avatar_url": "", "type": "Bot"});
    let author = pull_of(&pull).author;
    assert_eq!(author.login, "dependabot[bot]");
    assert!(author.bot);
    assert_eq!(author.avatar_url, None);
}

#[test]
fn an_empty_or_missing_body_is_none() {
    let mut pull = whole_pull();
    pull["body"] = json!("");
    assert_eq!(pull_of(&pull).body, None);
    pull["body"] = Value::Null;
    assert_eq!(pull_of(&pull).body, None);
}

#[test]
fn a_missing_state_number_and_head_read_as_empty() {
    let read = pull_of(&json!({}));
    assert_eq!(read.number, 0);
    assert_eq!(read.state, "");
    assert_eq!(read.head_sha, "");
    assert_eq!(read.head_ref, "");
    assert_eq!(read.head_repo, None);
    assert_eq!(read.author.login, "");
    assert!(!read.merged);
    assert!(!read.draft);
    assert!(read.requested_reviewers.is_empty());
}

#[test]
fn a_review_reads_its_author_state_commit_and_body() {
    let review = json!({
        "user": {"login": "bob", "type": "User"},
        "state": "CHANGES_REQUESTED",
        "commit_id": "f00d",
        "body": "Please rename it.",
        "submitted_at": "2026-12-02T12:00:00Z"
    });
    assert_eq!(
        review_of(&review),
        HubReview {
            author: "bob".into(),
            bot: false,
            state: "CHANGES_REQUESTED".into(),
            commit: Some("f00d".into()),
            body: Some("Please rename it.".into()),
            submitted_at: Some("2026-12-02T12:00:00Z".into()),
        }
    );
}

#[test]
fn a_review_without_a_commit_or_body_has_none_and_a_bot_is_marked() {
    let review = json!({
        "user": {"login": "lint[bot]", "type": "Bot"},
        "state": "COMMENTED",
        "body": ""
    });
    let read = review_of(&review);
    assert_eq!(read.commit, None);
    assert_eq!(read.body, None);
    assert_eq!(read.submitted_at, None);
    assert!(read.bot);
    assert_eq!(review_of(&json!({})).author, "");
    assert_eq!(review_of(&json!({})).state, "");
}

/// A GitHub whose pull request 7 and listing carry no `number`, beside one
/// that does.
async fn numberless_github() -> Github {
    async fn pull(UrlPath((_, _, number)): UrlPath<(String, String, i64)>) -> Json<Value> {
        if number == 7 {
            Json(json!({"title": "no number", "state": "open"}))
        } else {
            Json(json!({"number": number, "title": "fine", "state": "open"}))
        }
    }
    async fn listing() -> Json<Value> {
        Json(json!([
            {"title": "no number", "state": "open"},
            {"number": 8, "title": "fine", "state": "open"}
        ]))
    }
    let app = Router::new()
        .route("/repos/{owner}/{repo}/pulls", get(listing))
        .route("/repos/{owner}/{repo}/pulls/{number}", get(pull));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Github::new(reqwest::Client::new(), &base, "token")
}

#[tokio::test]
async fn a_pull_request_read_without_a_number_fails() {
    let github = numberless_github().await;
    let error = github.pull("acme", "widgets", 7).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "GitHub sent a pull request without a number"
    );
    assert_eq!(github.pull("acme", "widgets", 9).await.unwrap().number, 9);
}

#[tokio::test]
async fn a_listing_drops_the_entries_without_a_number() {
    let github = numberless_github().await;
    let page = github
        .pulls_page("acme", "widgets", "all", 1)
        .await
        .unwrap();
    assert_eq!(page.iter().map(|p| p.number).collect::<Vec<_>>(), [8]);
    let open = github.open_pulls("acme", "widgets").await.unwrap();
    assert_eq!(open.iter().map(|p| p.number).collect::<Vec<_>>(), [8]);
}
