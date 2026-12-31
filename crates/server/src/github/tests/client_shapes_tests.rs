//! What [`Github`] answers in the hub's shapes, against a fake GitHub that
//! serves one pull request's worth of JSON.

use super::Github;
use crate::hub::{HubCi, MergeHow};
use axum::http::StatusCode;
use axum::routing::{get, post, put, MethodRouter};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

/// The bodies of the merges a fake GitHub was asked for.
type Merges = Arc<Mutex<Vec<Value>>>;

fn answer(body: Value) -> MethodRouter {
    get(move || async move { Json(body) })
}

async fn serve(app: Router) -> Github {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Github::new(reqwest::Client::new(), &base, "token")
}

#[tokio::test]
async fn checks_joins_the_runs_and_the_statuses_of_a_commit() {
    let app = Router::new()
        .route(
            "/repos/acme/widgets/commits/f00d/check-runs",
            answer(json!({"total_count": 1, "check_runs": [
                {"id": 1, "name": "ci", "status": "completed", "conclusion": "success"}
            ]})),
        )
        .route(
            "/repos/acme/widgets/commits/f00d/status",
            answer(json!({"state": "pending", "statuses": [
                {"context": "deploy", "state": "pending"}
            ]})),
        );
    let read = serve(app).await.checks("acme", "widgets", "f00d").await;
    let read = read.unwrap();
    assert_eq!(read.state, HubCi::Running);
    let names: Vec<&str> = read.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["ci", "deploy"]);
}

#[tokio::test]
async fn check_notes_reads_the_annotations_of_one_run() {
    let app = Router::new().route(
        "/repos/acme/widgets/check-runs/15/annotations",
        answer(json!([{"path": "src/db.rs", "start_line": 12, "message": "careful"}])),
    );
    let notes = serve(app).await.check_notes("acme", "widgets", 15).await;
    let notes = notes.unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(
        (notes[0].path.as_str(), notes[0].start_line),
        ("src/db.rs", 12)
    );
}

#[tokio::test]
async fn files_and_line_comments_arrive_as_shapes() {
    let app = Router::new()
        .route(
            "/repos/acme/widgets/pulls/7/files",
            answer(json!([{"filename": "src/lib.rs", "status": "modified"}])),
        )
        .route(
            "/repos/acme/widgets/pulls/7/comments",
            answer(json!([{"id": 1, "line": 2}, {"id": 2, "line": null}])),
        );
    let github = serve(app).await;
    let files = github.pull_files("acme", "widgets", 7).await.unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "src/lib.rs");
    let comments = github.review_comments("acme", "widgets", 7).await.unwrap();
    let read: Vec<(&str, Option<i64>)> = comments.iter().map(|c| (c.id.as_str(), c.line)).collect();
    // One without a line is still returned; the screen leaves it out itself.
    assert_eq!(read, [("github-1", Some(2)), ("github-2", None)]);
}

#[tokio::test]
async fn unresolved_comments_come_from_the_review_threads() {
    let app = Router::new().route(
        "/graphql",
        post(|| async {
            Json(json!({"data": {"repository": {"pullRequest": {"reviewThreads": {"nodes": [
                {"isResolved": false, "comments": {"nodes": [{"path": "a.rs", "line": 1, "body": "open"}]}},
                {"isResolved": true, "comments": {"nodes": [{"path": "a.rs", "line": 2, "body": "done"}]}}
            ]}}}}}))
        }),
    );
    let github = serve(app).await;
    let read = github.unresolved_comments("acme", "widgets", 7).await;
    let bodies: Vec<String> = read.unwrap().into_iter().map(|c| c.body).collect();
    assert_eq!(bodies, ["open"]);
}

#[tokio::test]
async fn unresolved_comments_fall_back_to_rest_when_the_threads_cannot_be_read() {
    let app = Router::new()
        .route("/graphql", post(|| async { StatusCode::BAD_GATEWAY }))
        .route(
            "/repos/acme/widgets/pulls/7/comments",
            answer(json!([
                {"path": "a.rs", "line": 3, "body": "keep"},
                {"path": "b.rs", "line": null, "body": "outdated"}
            ])),
        );
    let github = serve(app).await;
    let read = github.unresolved_comments("acme", "widgets", 7).await;
    let bodies: Vec<String> = read.unwrap().into_iter().map(|c| c.body).collect();
    assert_eq!(bodies, ["keep"]);
}

#[tokio::test]
async fn a_repository_and_an_account_arrive_as_shapes() {
    let app = Router::new()
        .route("/user", answer(json!({"login": "ada", "name": "Ada"})))
        .route(
            "/repos/acme/widgets",
            answer(json!({
                "description": "Widgets",
                "permissions": {"push": false},
                "allow_merge_commit": false,
                "allow_rebase_merge": false
            })),
        );
    let github = serve(app).await;
    assert_eq!(github.user().await.unwrap().login, "ada");
    let repo = github.repo("acme", "widgets").await.unwrap();
    assert_eq!(repo.description.as_deref(), Some("Widgets"));
    assert_eq!(repo.can_push, Some(false));
    assert_eq!(repo.merge_methods, [MergeHow::Squash]);
}

#[tokio::test]
async fn each_way_to_merge_is_sent_in_github_s_word() {
    let merges = Merges::default();
    let seen = merges.clone();
    let app = Router::new().route(
        "/repos/acme/widgets/pulls/7/merge",
        put(move |Json(body): Json<Value>| async move {
            seen.lock().unwrap().push(body);
            Json(json!({"sha": "feed"}))
        }),
    );
    let github = serve(app).await;
    for how in [MergeHow::Merge, MergeHow::Squash, MergeHow::Rebase] {
        let sha = github.merge("acme", "widgets", 7, how, "f00d").await;
        assert_eq!(sha.unwrap().as_deref(), Some("feed"));
    }
    assert_eq!(
        *merges.lock().unwrap(),
        [
            json!({"merge_method": "merge", "sha": "f00d"}),
            json!({"merge_method": "squash", "sha": "f00d"}),
            json!({"merge_method": "rebase", "sha": "f00d"}),
        ]
    );
}
