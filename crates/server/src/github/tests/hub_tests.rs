//! [`Github`] behind the [`Hub`] trait: every call is made through `dyn Hub`,
//! against a fake GitHub that records what it was asked, so a method wired to
//! the wrong request (or to itself) shows.

use super::Github;
use crate::hub::{CiRun, FailedRun, Hub, HubCi, MergeHow, NewLineComment, NewReview};
use axum::extract::State;
use axum::http::{Method, StatusCode, Uri};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::mem;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

/// Each request as `METHOD path?query`, with its JSON body.
type Asked = Arc<Mutex<Vec<(String, Value)>>>;

const REPO: &str = "/repos/acme/widgets";

/// What the fake answers for the path under [`REPO`]; anything else is a 404.
fn body_for(method: &Method, path: &str) -> Option<Value> {
    let pull = json!({"number": 7, "title": "Widgets"});
    let answer = match (method.as_str(), path) {
        ("GET", "") => json!({"description": "Widgets"}),
        ("GET", "/pulls") => json!([pull]),
        ("GET", "/pulls/7") => pull,
        ("GET", "/pulls/7/files") => json!([{"filename": "a.rs", "status": "modified"}]),
        ("GET", "/pulls/7/reviews") => json!([{"user": {"login": "ada"}, "state": "APPROVED"}]),
        ("POST", "/pulls/7/reviews") => {
            json!({"user": {"login": "ada"}, "state": "CHANGES_REQUESTED"})
        }
        ("GET", "/pulls/7/comments") => json!([{"id": 1, "path": "a.rs", "line": 2, "body": "x"}]),
        ("PUT", "/pulls/7/merge") => json!({"sha": "feed"}),
        ("PUT", "/pulls/7/update-branch") => json!({}),
        ("POST", "/pulls/7/requested_reviewers") => json!({}),
        ("GET", "/commits/f00d/check-runs") => json!({"check_runs": [
            {"id": 15, "name": "ci", "status": "completed", "conclusion": "success"}
        ]}),
        ("GET", "/commits/f00d/status") => json!({"state": "pending", "statuses": []}),
        ("GET", "/check-runs/15/annotations") => {
            json!([{"path": "a.rs", "start_line": 12, "message": "careful"}])
        }
        ("GET", "/compare/main...f00d") => json!({"behind_by": 3}),
        ("GET", "/commits") => json!([{"sha": "f00d"}]),
        ("GET", "/git/ref/heads/topic") => json!({"ref": "refs/heads/topic"}),
        ("DELETE", "/git/refs/heads/topic") => json!({}),
        ("GET", "/actions/runs") => json!({"workflow_runs": [
            {"id": 41, "status": "completed", "conclusion": "failure", "run_attempt": 2},
            {"id": 42, "status": "completed", "conclusion": "success"}
        ]}),
        ("GET", "/actions/runs/41") => json!({"status": "completed", "run_attempt": 2}),
        ("POST", "/actions/runs/41/rerun-failed-jobs") => json!({}),
        _ => return None,
    };
    Some(answer)
}

async fn fake(
    State(asked): State<Asked>,
    method: Method,
    uri: Uri,
    body: String,
) -> (StatusCode, Json<Value>) {
    let body = serde_json::from_str(&body).unwrap_or(Value::Null);
    asked
        .lock()
        .unwrap()
        .push((format!("{method} {uri}"), body));
    let answer = match uri.path() {
        "/user" => Some(json!({"login": "ada"})),
        // A person's threads cannot be read here, so the REST comments answer.
        "/graphql" => None,
        path => path
            .strip_prefix(REPO)
            .and_then(|path| body_for(&method, path)),
    };
    match answer {
        Some(answer) => (StatusCode::OK, Json(answer)),
        None => (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"}))),
    }
}

async fn hub() -> (Arc<dyn Hub>, Asked) {
    let asked = Asked::default();
    let app = Router::new().fallback(fake).with_state(asked.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let github = Github::new(reqwest::Client::new(), &base, "token");
    (Arc::new(github), asked)
}

/// The requests so far, forgetting them.
fn taken(asked: &Asked) -> Vec<(String, Value)> {
    mem::take(&mut *asked.lock().unwrap())
}

/// The one request so far, without its query.
fn only_path(asked: &Asked) -> String {
    let asked = taken(asked);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let path = asked[0].0.split('?').next().unwrap();
    path.replace(REPO, "")
}

#[tokio::test]
async fn recent_pulls_asks_for_the_first_page_of_every_state() {
    let (hub, asked) = hub().await;
    let pulls = hub.recent_pulls("acme", "widgets").await.unwrap();
    assert_eq!(pulls.len(), 1);
    assert_eq!(pulls[0].number, 7);
    let asked = taken(&asked);
    assert_eq!(asked.len(), 1, "one page only");
    let (path, query) = asked[0].0.split_once('?').unwrap();
    assert_eq!(path, "GET /repos/acme/widgets/pulls");
    let query: Vec<&str> = query.split('&').collect();
    assert!(query.contains(&"state=all"), "{query:?}");
    assert!(query.contains(&"page=1"), "{query:?}");
}

#[tokio::test]
async fn open_pulls_asks_for_the_open_ones() {
    let (hub, asked) = hub().await;
    let pulls = hub.open_pulls("acme", "widgets").await.unwrap();
    assert_eq!(pulls.len(), 1);
    assert!(taken(&asked)[0].0.contains("state=open"));
}

#[tokio::test]
async fn a_review_that_does_not_approve_requests_changes_with_its_note_and_comments() {
    let (hub, asked) = hub().await;
    let review = NewReview {
        approve: false,
        note: Some("Two things."),
        comments: &[NewLineComment {
            path: "src/lib.rs",
            line: 12,
            side: "RIGHT",
            body: "careful",
        }],
    };
    let made = hub.review("acme", "widgets", 7, &review).await.unwrap();
    assert_eq!(made.author, "ada");
    assert_eq!(made.state, "CHANGES_REQUESTED");
    assert_eq!(
        taken(&asked),
        [(
            "POST /repos/acme/widgets/pulls/7/reviews".to_string(),
            json!({
                "event": "REQUEST_CHANGES",
                "body": "Two things.",
                "comments": [
                    {"path": "src/lib.rs", "line": 12, "side": "RIGHT", "body": "careful"}
                ]
            })
        )]
    );
}

#[tokio::test]
async fn an_approving_review_says_so_and_needs_no_note() {
    let (hub, asked) = hub().await;
    let review = NewReview {
        approve: true,
        note: None,
        comments: &[],
    };
    hub.review("acme", "widgets", 7, &review).await.unwrap();
    assert_eq!(
        taken(&asked)[0].1,
        json!({"event": "APPROVE", "comments": []})
    );
}

#[tokio::test]
async fn ci_runs_are_github_s_workflow_runs() {
    let (hub, asked) = hub().await;
    let failed = hub.failed_ci_runs("acme", "widgets", "f00d").await.unwrap();
    assert_eq!(failed, [FailedRun { id: 41, attempt: 2 }]);
    assert!(taken(&asked)[0].0.contains("head_sha=f00d"));

    let run = hub.ci_run("acme", "widgets", 41).await.unwrap();
    assert_eq!(
        run,
        CiRun {
            attempt: 2,
            completed: true
        }
    );
    assert_eq!(only_path(&asked), "GET /actions/runs/41");

    hub.rerun_failed("acme", "widgets", 41).await.unwrap();
    assert_eq!(only_path(&asked), "POST /actions/runs/41/rerun-failed-jobs");
}

#[tokio::test]
async fn the_account_and_the_repository_are_read() {
    let (hub, asked) = hub().await;
    assert_eq!(hub.account().await.unwrap().login, "ada");
    assert_eq!(only_path(&asked), "GET /user");
    let info = hub.repo_info("acme", "widgets").await.unwrap();
    assert_eq!(info.description.as_deref(), Some("Widgets"));
    assert_eq!(only_path(&asked), "GET ");
    hub.can_list_pulls("acme", "widgets").await.unwrap();
    assert_eq!(only_path(&asked), "GET /pulls");
    assert!(hub.has_commits("acme", "widgets").await.unwrap());
    assert_eq!(only_path(&asked), "GET /commits");
}

#[tokio::test]
async fn what_a_pull_request_holds_is_read() {
    let (hub, asked) = hub().await;
    assert_eq!(hub.pull("acme", "widgets", 7).await.unwrap().number, 7);
    assert_eq!(only_path(&asked), "GET /pulls/7");
    let files = hub.files("acme", "widgets", 7).await.unwrap();
    assert_eq!(files[0].path, "a.rs");
    assert_eq!(only_path(&asked), "GET /pulls/7/files");
    let reviews = hub.reviews("acme", "widgets", 7).await.unwrap();
    assert_eq!(reviews[0].state, "APPROVED");
    assert_eq!(only_path(&asked), "GET /pulls/7/reviews");
    let comments = hub.line_comments("acme", "widgets", 7).await.unwrap();
    assert_eq!(comments[0].id, "github-1");
    assert_eq!(only_path(&asked), "GET /pulls/7/comments");
    let unresolved = hub.unresolved_comments("acme", "widgets", 7).await.unwrap();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(taken(&asked)[0].0, "POST /graphql");
}

#[tokio::test]
async fn a_commit_s_checks_and_distance_are_read() {
    let (hub, asked) = hub().await;
    let checks = hub.checks("acme", "widgets", "f00d").await.unwrap();
    assert_eq!(checks.state, HubCi::Passing);
    taken(&asked);
    let behind = hub.behind_by("acme", "widgets", "main", "f00d").await;
    assert_eq!(behind.unwrap(), Some(3));
    assert_eq!(only_path(&asked), "GET /compare/main...f00d");
}

#[tokio::test]
async fn merging_and_branches_reach_github() {
    let (hub, asked) = hub().await;
    let merged = hub
        .merge("acme", "widgets", 7, MergeHow::Squash, "f00d")
        .await;
    assert_eq!(merged.unwrap().as_deref(), Some("feed"));
    assert_eq!(
        taken(&asked),
        [(
            "PUT /repos/acme/widgets/pulls/7/merge".to_string(),
            json!({"merge_method": "squash", "sha": "f00d"})
        )]
    );
    hub.update_branch("acme", "widgets", 7, "f00d")
        .await
        .unwrap();
    assert_eq!(
        taken(&asked),
        [(
            "PUT /repos/acme/widgets/pulls/7/update-branch".to_string(),
            json!({"expected_head_sha": "f00d"})
        )]
    );
    let there = hub.branch_exists("acme", "widgets", "topic").await;
    assert!(there.unwrap());
    let gone = hub.branch_exists("acme", "widgets", "gone").await;
    assert!(!gone.unwrap());
    taken(&asked);
    hub.delete_branch("acme", "widgets", "topic").await.unwrap();
    assert_eq!(only_path(&asked), "DELETE /git/refs/heads/topic");
}

#[tokio::test]
async fn github_offers_reviewer_requests_and_check_details() {
    let (hub, asked) = hub().await;
    let requests = hub.reviewer_requests().expect("GitHub can ask for reviews");
    requests
        .request_reviewers("acme", "widgets", 7, &["ada".to_string()])
        .await
        .unwrap();
    assert_eq!(
        taken(&asked),
        [(
            "POST /repos/acme/widgets/pulls/7/requested_reviewers".to_string(),
            json!({"reviewers": ["ada"]})
        )]
    );
    let details = hub.check_details().expect("GitHub annotates its checks");
    let notes = details.check_notes("acme", "widgets", 15).await.unwrap();
    assert_eq!(notes[0].start_line, 12);
    assert_eq!(only_path(&asked), "GET /check-runs/15/annotations");
}
