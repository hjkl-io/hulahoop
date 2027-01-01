//! A repository's issues and their comments, asked for through `dyn Hub`
//! against a fake GitHub that records each request's path and query.

use super::read::{issue_of, milestone_of};
use super::Github;
use crate::hub::{Hub, HubError, HubIssue, HubIssueComment, HubIssues, HubMilestone, HubUser};
use axum::extract::{Query, State};
use axum::http::{StatusCode, Uri};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

/// Each request's path, with its query decoded.
type Asked = Arc<Mutex<Vec<(String, HashMap<String, String>)>>>;

const SINCE: &str = "2026-01-01T00:00:00Z";

fn listing() -> Value {
    json!([
        {
            "number": 3,
            "title": "Widgets wobble",
            "body": "They wobble.",
            "html_url": "https://github.com/acme/widgets/issues/3",
            "url": "https://api.github.com/repos/acme/widgets/issues/3",
            "state": "open",
            "user": {"login": "ada", "type": "User", "avatar_url": "https://avatars/ada"},
            "milestone": {"number": 2, "title": "Beta", "state": "open"},
            "created_at": "2026-01-01T08:00:00Z",
            "updated_at": "2026-01-02T08:00:00Z"
        },
        {
            "number": 4,
            "title": "Widen the widget",
            "html_url": "https://github.com/acme/widgets/pull/4",
            "state": "open",
            "user": {"login": "ada", "type": "User"},
            "pull_request": {},
            "created_at": "2026-01-01T08:00:00Z",
            "updated_at": "2026-01-02T09:00:00Z"
        },
        {
            "number": 5,
            "title": "Bump gears",
            "body": null,
            "html_url": "https://github.com/acme/widgets/issues/5",
            "state": "closed",
            "user": {"login": "gears[bot]", "type": "Bot"},
            "milestone": null,
            "created_at": "2025-12-01T08:00:00Z",
            "updated_at": "2026-01-03T08:00:00Z"
        }
    ])
}

fn comments() -> Value {
    json!([
        {
            "id": 812,
            "issue_url": "https://api.github.com/repos/acme/widgets/issues/3",
            "html_url": "https://github.com/acme/widgets/issues/3#issuecomment-812",
            "body": "Mine too.",
            "user": {"login": "bob", "type": "User"},
            "created_at": "2026-01-02T08:00:00Z",
            "updated_at": "2026-01-02T10:00:00Z"
        },
        {"id": 813, "body": "On nothing.", "user": {"login": "bob", "type": "User"}}
    ])
}

fn record(asked: &Asked, uri: &Uri) {
    let Query(query) = Query::try_from_uri(uri).unwrap();
    asked.lock().unwrap().push((uri.path().to_string(), query));
}

async fn serve(app: Router) -> Arc<dyn Hub> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Arc::new(Github::new(reqwest::Client::new(), &base, "token"))
}

/// GitHub with three entries in its issue listing and two comments.
async fn hub() -> (Arc<dyn Hub>, Asked) {
    let asked = Asked::default();
    let app = Router::new()
        .route(
            "/repos/acme/widgets/issues",
            get(|State(asked): State<Asked>, uri: Uri| async move {
                record(&asked, &uri);
                Json(listing())
            }),
        )
        .route(
            "/repos/acme/widgets/issues/comments",
            get(|State(asked): State<Asked>, uri: Uri| async move {
                record(&asked, &uri);
                Json(comments())
            }),
        )
        .with_state(asked.clone());
    (serve(app).await, asked)
}

/// GitHub refusing everything.
async fn refusing() -> Arc<dyn Hub> {
    let message = "Resource not accessible by personal access token";
    serve(Router::new().fallback(move || async move {
        (StatusCode::FORBIDDEN, Json(json!({"message": message})))
    }))
    .await
}

fn issues(hub: &Arc<dyn Hub>) -> &dyn HubIssues {
    hub.issues().expect("GitHub has issues")
}

/// The query of the one request made, which went to `path`.
fn only_query(asked: &Asked, path: &str) -> HashMap<String, String> {
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].0, path);
    asked[0].1.clone()
}

fn query(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[tokio::test]
async fn issues_since_answers_the_issues_and_never_a_pull_request() {
    let (hub, asked) = hub().await;
    let found = issues(&hub)
        .issues_since("acme", "widgets", Some(SINCE))
        .await
        .unwrap();
    let expected = [
        HubIssue {
            number: 3,
            title: "Widgets wobble".into(),
            body: Some("They wobble.".into()),
            url: "https://github.com/acme/widgets/issues/3".into(),
            state: "open".into(),
            author: HubUser {
                login: "ada".into(),
                avatar_url: Some("https://avatars/ada".into()),
                bot: false,
            },
            created_at: Some("2026-01-01T08:00:00Z".into()),
            updated_at: Some("2026-01-02T08:00:00Z".into()),
            milestone: Some(2),
        },
        HubIssue {
            number: 5,
            title: "Bump gears".into(),
            body: None,
            url: "https://github.com/acme/widgets/issues/5".into(),
            state: "closed".into(),
            author: HubUser {
                login: "gears[bot]".into(),
                avatar_url: None,
                bot: true,
            },
            created_at: Some("2025-12-01T08:00:00Z".into()),
            updated_at: Some("2026-01-03T08:00:00Z".into()),
            milestone: None,
        },
    ];
    assert_eq!(found, expected);
    assert_eq!(
        only_query(&asked, "/repos/acme/widgets/issues"),
        query(&[
            ("state", "all"),
            ("sort", "updated"),
            ("direction", "asc"),
            ("since", SINCE),
            ("per_page", "100"),
            ("page", "1"),
        ])
    );
}

#[tokio::test]
async fn without_a_moment_no_since_is_sent() {
    let (hub, asked) = hub().await;
    let issues = issues(&hub);
    issues.issues_since("acme", "widgets", None).await.unwrap();
    issues
        .issue_comments_since("acme", "widgets", None)
        .await
        .unwrap();
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    for (path, query) in asked.iter() {
        assert!(!query.contains_key("since"), "{path}: {query:?}");
    }
}

#[tokio::test]
async fn issue_comments_since_reads_the_number_from_the_issue_url() {
    let (hub, asked) = hub().await;
    let found = issues(&hub)
        .issue_comments_since("acme", "widgets", Some(SINCE))
        .await
        .unwrap();
    let expected = [HubIssueComment {
        id: "github-812".into(),
        issue_number: 3,
        body: "Mine too.".into(),
        author: HubUser {
            login: "bob".into(),
            avatar_url: None,
            bot: false,
        },
        created_at: Some("2026-01-02T08:00:00Z".into()),
        updated_at: Some("2026-01-02T10:00:00Z".into()),
    }];
    assert_eq!(found, expected, "the one that names no issue is dropped");
    assert_eq!(
        only_query(&asked, "/repos/acme/widgets/issues/comments"),
        query(&[
            ("sort", "updated"),
            ("direction", "asc"),
            ("since", SINCE),
            ("per_page", "100"),
            ("page", "1"),
        ])
    );
}

#[tokio::test]
async fn a_refusal_is_a_hub_error_with_its_status() {
    let hub = refusing().await;
    let issues = issues(&hub);
    let listed = issues.issues_since("acme", "widgets", None).await;
    let error = listed.unwrap_err();
    assert_eq!(HubError::of(&error).unwrap().status, Some(403));
    let commented = issues.issue_comments_since("acme", "widgets", None).await;
    let error = commented.unwrap_err();
    assert_eq!(HubError::of(&error).unwrap().status, Some(403));
}

#[test]
fn an_issue_with_nothing_in_it_reads_as_defaults() {
    let nothing = HubIssue {
        number: 0,
        title: String::new(),
        body: None,
        url: String::new(),
        state: String::new(),
        author: HubUser {
            login: String::new(),
            avatar_url: None,
            bot: false,
        },
        created_at: None,
        updated_at: None,
        milestone: None,
    };
    assert_eq!(issue_of(&json!({})), nothing);
    assert_eq!(issue_of(&json!({"body": " \n "})), nothing);
}

#[test]
fn a_milestone_with_nothing_in_it_reads_as_defaults() {
    let nothing = HubMilestone {
        number: 0,
        title: String::new(),
        url: String::new(),
        state: String::new(),
    };
    assert_eq!(milestone_of(&json!({})), nothing);
}

#[test]
fn github_offers_issues() {
    let github = Github::new(reqwest::Client::new(), "http://localhost", "token");
    assert!(Hub::issues(&github).is_some());
}
