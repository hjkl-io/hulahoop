//! Writing issues and milestones, asked for through `dyn Hub` against a fake
//! GitHub that records each request and answers them all alike.

use super::Github;
use crate::hub::{
    CloseAs, Hub, HubError, HubIssue, HubIssueComment, HubIssues, HubMilestone, HubUser,
    IssueChange, NewIssue,
};
use anyhow::{Error, Result};
use axum::extract::State;
use axum::http::{Method, StatusCode, Uri};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

/// Each request as `METHOD path?query`, with its JSON body.
type Asked = Arc<Mutex<Vec<(String, Value)>>>;

/// GitHub answering every request with `status` and `answer`.
async fn github(status: StatusCode, answer: Value) -> (Arc<dyn Hub>, Asked) {
    let asked = Asked::default();
    let record = move |State(asked): State<Asked>, method: Method, uri: Uri, body: String| async move {
        let body = serde_json::from_str(&body).unwrap_or(Value::Null);
        asked
            .lock()
            .unwrap()
            .push((format!("{method} {uri}"), body));
        (status, Json(answer))
    };
    let app = Router::new().fallback(record).with_state(asked.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let github = Github::new(reqwest::Client::new(), &base, "token");
    (Arc::new(github), asked)
}

fn issues(hub: &Arc<dyn Hub>) -> &dyn HubIssues {
    hub.issues().expect("GitHub has issues")
}

/// The one request made, and the body it carried.
fn only(asked: &Asked) -> (String, Value) {
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "{asked:?}");
    asked[0].clone()
}

fn issue_json() -> Value {
    json!({
        "number": 7,
        "title": "Widgets wobble",
        "body": "Badly.",
        "html_url": "https://github.com/acme/widgets/issues/7",
        "state": "open",
        "user": {"login": "hulahoop[bot]", "type": "Bot"},
        "milestone": {"number": 2, "title": "Beta"},
        "created_at": "2026-01-01T08:00:00Z",
        "updated_at": "2026-01-02T08:00:00Z"
    })
}

fn issue_read() -> HubIssue {
    HubIssue {
        number: 7,
        title: "Widgets wobble".into(),
        body: Some("Badly.".into()),
        url: "https://github.com/acme/widgets/issues/7".into(),
        state: "open".into(),
        author: HubUser {
            login: "hulahoop[bot]".into(),
            avatar_url: None,
            bot: true,
        },
        created_at: Some("2026-01-01T08:00:00Z".into()),
        updated_at: Some("2026-01-02T08:00:00Z".into()),
        milestone: Some(2),
    }
}

fn milestone_json(number: i64, title: &str, state: &str) -> Value {
    json!({
        "number": number,
        "title": title,
        "html_url": format!("https://github.com/acme/widgets/milestone/{number}"),
        "url": format!("https://api.github.com/repos/acme/widgets/milestones/{number}"),
        "state": state
    })
}

fn milestone_read(number: i64, title: &str, state: &str) -> HubMilestone {
    HubMilestone {
        number,
        title: title.into(),
        url: format!("https://github.com/acme/widgets/milestone/{number}"),
        state: state.into(),
    }
}

/// What each of the four writes fails with.
async fn write_errors(hub: &Arc<dyn Hub>) -> [(&'static str, Error); 4] {
    let issues = issues(hub);
    let new = NewIssue {
        title: "Widgets wobble",
        body: "Badly.",
        milestone: None,
    };
    let change = IssueChange::default();
    let created = issues.create_issue("acme", "widgets", &new).await;
    let changed = issues.change_issue("acme", "widgets", 7, &change).await;
    let opened = issues.create_milestone("acme", "widgets", "Beta").await;
    let renamed = issues.rename_milestone("acme", "widgets", 3, "Beta").await;
    [
        ("create_issue", created.unwrap_err()),
        ("change_issue", changed.unwrap_err()),
        ("create_milestone", opened.unwrap_err()),
        ("rename_milestone", renamed.unwrap_err()),
    ]
}

#[tokio::test]
async fn create_issue_posts_the_title_and_text_and_a_milestone_only_when_given() {
    let bare = json!({"title": "Widgets wobble", "body": "Badly."});
    let placed = json!({"title": "Widgets wobble", "body": "Badly.", "milestone": 2});
    for (milestone, sent) in [(None, bare), (Some(2), placed)] {
        let (hub, asked) = github(StatusCode::CREATED, issue_json()).await;
        let new = NewIssue {
            title: "Widgets wobble",
            body: "Badly.",
            milestone,
        };
        let created = issues(&hub).create_issue("acme", "widgets", &new).await;
        assert_eq!(created.unwrap(), issue_read());
        let path = "POST /repos/acme/widgets/issues".to_string();
        assert_eq!(only(&asked), (path, sent));
    }
}

#[tokio::test]
async fn change_issue_patches_only_the_fields_given() {
    let cases = [
        (
            IssueChange {
                milestone: Some(Some(2)),
                ..IssueChange::default()
            },
            json!({"milestone": 2}),
        ),
        (
            IssueChange {
                milestone: Some(None),
                ..IssueChange::default()
            },
            json!({"milestone": null}),
        ),
        (
            IssueChange {
                title: Some("Widgets wobble"),
                body: Some("Badly."),
                ..IssueChange::default()
            },
            json!({"title": "Widgets wobble", "body": "Badly."}),
        ),
        (
            IssueChange {
                body: Some(""),
                ..IssueChange::default()
            },
            json!({"body": ""}),
        ),
        (
            IssueChange {
                close: Some(CloseAs::Completed),
                ..IssueChange::default()
            },
            json!({"state": "closed", "state_reason": "completed"}),
        ),
        (
            IssueChange {
                close: Some(CloseAs::NotPlanned),
                ..IssueChange::default()
            },
            json!({"state": "closed", "state_reason": "not_planned"}),
        ),
    ];
    for (change, sent) in cases {
        let (hub, asked) = github(StatusCode::OK, issue_json()).await;
        let changed = issues(&hub)
            .change_issue("acme", "widgets", 7, &change)
            .await;
        assert_eq!(changed.unwrap(), issue_read());
        let path = "PATCH /repos/acme/widgets/issues/7".to_string();
        assert_eq!(only(&asked), (path, sent));
    }
}

#[tokio::test]
async fn milestones_lists_the_open_and_the_closed() {
    let listing = json!([
        milestone_json(2, "Beta", "open"),
        milestone_json(1, "Alpha", "closed"),
        {"title": "No number"}
    ]);
    let (hub, asked) = github(StatusCode::OK, listing).await;
    let found: Result<Vec<HubMilestone>> = issues(&hub).milestones("acme", "widgets").await;
    let expected = [
        milestone_read(2, "Beta", "open"),
        milestone_read(1, "Alpha", "closed"),
    ];
    assert_eq!(found.unwrap(), expected);

    let (request, _) = only(&asked);
    let (path, query) = request.split_once('?').expect("a query");
    assert_eq!(path, "GET /repos/acme/widgets/milestones");
    let mut query: Vec<&str> = query.split('&').collect();
    query.sort_unstable();
    assert_eq!(query, ["page=1", "per_page=100", "state=all"]);
}

#[tokio::test]
async fn create_milestone_posts_the_title() {
    let answer = milestone_json(3, "Beta", "open");
    let (hub, asked) = github(StatusCode::CREATED, answer).await;
    let created = issues(&hub)
        .create_milestone("acme", "widgets", "Beta")
        .await;
    assert_eq!(created.unwrap(), milestone_read(3, "Beta", "open"));
    let path = "POST /repos/acme/widgets/milestones".to_string();
    assert_eq!(only(&asked), (path, json!({"title": "Beta"})));
}

#[tokio::test]
async fn rename_milestone_patches_the_title() {
    let answer = milestone_json(3, "Gamma", "closed");
    let (hub, asked) = github(StatusCode::OK, answer).await;
    let renamed = issues(&hub)
        .rename_milestone("acme", "widgets", 3, "Gamma")
        .await;
    assert_eq!(renamed.unwrap(), milestone_read(3, "Gamma", "closed"));
    let path = "PATCH /repos/acme/widgets/milestones/3".to_string();
    assert_eq!(only(&asked), (path, json!({"title": "Gamma"})));
}

#[tokio::test]
async fn a_refused_write_is_a_hub_error_with_its_status() {
    let message = json!({"message": "Resource not accessible by integration"});
    let (hub, _) = github(StatusCode::FORBIDDEN, message).await;
    for (write, error) in write_errors(&hub).await {
        let refused = HubError::of(&error).unwrap_or_else(|| panic!("{write}: {error}"));
        assert_eq!(refused.status, Some(403), "{write}");
    }
}

#[tokio::test]
async fn a_write_answered_without_a_number_fails() {
    let (hub, asked) = github(StatusCode::OK, json!({})).await;
    for (write, error) in write_errors(&hub).await {
        let said = error.to_string();
        assert!(said.contains("without a number"), "{write}: {said}");
    }
    assert_eq!(asked.lock().unwrap().len(), 4, "each was sent once");
}

#[tokio::test]
async fn comment_on_issue_posts_the_text_and_reads_the_comment() {
    let answer = json!({
        "id": 812,
        "issue_url": "https://api.github.com/repos/acme/widgets/issues/7",
        "body": "Fixed.",
        "user": {"login": "hulahoop[bot]", "type": "Bot"},
        "created_at": "2026-01-03T08:00:00Z",
        "updated_at": "2026-01-03T08:00:00Z"
    });
    let (hub, asked) = github(StatusCode::CREATED, answer).await;
    let written = issues(&hub)
        .comment_on_issue("acme", "widgets", 7, "Fixed.")
        .await;
    let expected = HubIssueComment {
        id: "github-812".into(),
        issue_number: 7,
        body: "Fixed.".into(),
        author: HubUser {
            login: "hulahoop[bot]".into(),
            avatar_url: None,
            bot: true,
        },
        created_at: Some("2026-01-03T08:00:00Z".into()),
        updated_at: Some("2026-01-03T08:00:00Z".into()),
    };
    assert_eq!(written.unwrap(), expected);
    let path = "POST /repos/acme/widgets/issues/7/comments".to_string();
    assert_eq!(only(&asked), (path, json!({"body": "Fixed."})));
}

#[tokio::test]
async fn a_comment_answered_without_its_issue_fails() {
    let (hub, _) = github(StatusCode::CREATED, json!({"id": 812})).await;
    let written = issues(&hub)
        .comment_on_issue("acme", "widgets", 7, "Fixed.")
        .await;
    assert_eq!(
        written.unwrap_err().to_string(),
        "GitHub answered the new comment without its issue"
    );
}

#[tokio::test]
async fn a_refused_comment_is_a_hub_error_with_its_status() {
    let message = json!({"message": "Resource not accessible by integration"});
    let (hub, _) = github(StatusCode::FORBIDDEN, message).await;
    let written = issues(&hub)
        .comment_on_issue("acme", "widgets", 7, "Fixed.")
        .await;
    let error = written.unwrap_err();
    let refused = HubError::of(&error).expect("a hub's refusal");
    assert_eq!(refused.status, Some(403));
}
