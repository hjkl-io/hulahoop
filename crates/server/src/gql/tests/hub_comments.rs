//! `addComment` with `postToHub`, and what the app reads to offer it:
//! `Issue.canPostToHub` and `Comment.postedToHub`.

use super::hub_issues::TableReads;
use crate::gql::testing::schema_as_owner;
use crate::hub::tests::memory_world::{memory_world, MemoryWorld};
use crate::issue_sync::IssueSync;
use async_graphql::Response;
use serde_json::{json, Value};

async fn execute(w: &MemoryWorld, document: String) -> Response {
    let schema = schema_as_owner(w.shared_engine().await).await;
    schema.execute(document).await
}

async fn data(w: &MemoryWorld, document: String) -> Value {
    let response = execute(w, document).await;
    assert!(response.errors.is_empty(), "{:?}", response.errors);
    response.data.into_json().unwrap()
}

/// `addComment` of `body` on the world's task. `more` is a further argument.
fn add(w: &MemoryWorld, body: &str, more: &str) -> String {
    format!(
        r#"mutation {{ addComment(issueId: "{}", body: "{body}" {more}) {{
            body authorType postedToHub
        }} }}"#,
        w.issue
    )
}

/// Asks for the task's comments as the app lists them.
fn thread(w: &MemoryWorld) -> String {
    format!(
        r#"{{ issue(id: "{}") {{ comments(newestFirst: false) {{ body postedToHub }} }} }}"#,
        w.issue
    )
}

async fn listed(w: &MemoryWorld) -> Value {
    data(w, thread(w)).await["issue"]["comments"].clone()
}

#[tokio::test]
async fn a_comment_is_posted_only_when_asked() {
    let w = memory_world().await;
    w.link_task().await;
    for (body, more, posted) in [
        ("Left out.", "", false),
        ("Said no.", "postToHub: false", false),
        ("Said null.", "postToHub: null", false),
        ("Said yes.", "postToHub: true", true),
    ] {
        let added = data(&w, add(&w, body, more)).await;
        assert_eq!(
            added["addComment"],
            json!({ "body": body, "authorType": "human", "postedToHub": posted })
        );
    }
    let on_hub = w.hub.issue_comments(8);
    assert_eq!(on_hub.len(), 1);
    assert!(on_hub[0].body.starts_with("Said yes.\n\n— "));
    assert_eq!(
        listed(&w).await,
        json!([
            { "body": "Left out.", "postedToHub": false },
            { "body": "Said no.", "postedToHub": false },
            { "body": "Said null.", "postedToHub": false },
            { "body": "Said yes.", "postedToHub": true },
        ])
    );
}

#[tokio::test]
async fn a_task_says_whether_its_comments_can_be_posted() {
    let w = memory_world().await;
    let asked = format!(r#"{{ issue(id: "{}") {{ canPostToHub }} }}"#, w.issue);
    let unlinked = data(&w, asked.clone()).await;
    assert_eq!(unlinked["issue"], json!({ "canPostToHub": false }));

    w.link_task().await;
    let owner = w.engine.db.local_user_id().await.unwrap();
    for (mode, can) in [
        (IssueSync::Inbound, true),
        (IssueSync::TwoWay, true),
        (IssueSync::Off, false),
    ] {
        w.engine.set_issue_sync(owner, w.repo, mode).await.unwrap();
        let answer = data(&w, asked.clone()).await;
        assert_eq!(answer["issue"], json!({ "canPostToHub": can }), "{mode:?}");
    }
}

#[tokio::test]
async fn a_refused_post_is_the_mutations_error_and_stores_nothing() {
    let w = memory_world().await;
    w.link_task().await;
    let owner = w.engine.db.local_user_id().await.unwrap();
    w.engine
        .set_issue_sync(owner, w.repo, IssueSync::Off)
        .await
        .unwrap();
    let refused = execute(&w, add(&w, "Fixed.", "postToHub: true")).await;
    assert_eq!(refused.errors.len(), 1);
    assert_eq!(
        refused.errors[0].message,
        "Issue sync is off for `widgets`, so nothing is posted there."
    );
    assert_eq!(listed(&w).await, json!([]));
    assert_eq!(w.hub.issue_comments(8), []);
}

#[tokio::test]
async fn a_thread_reads_which_comments_were_posted_in_one_statement() {
    let w = memory_world().await;
    w.link_task().await;
    let engine = w.shared_engine().await;
    let schema = schema_as_owner(engine.clone()).await;
    for (body, more) in [
        ("One.", "postToHub: true"),
        ("Two.", "postToHub: true"),
        ("Three.", ""),
    ] {
        let added = schema.execute(add(&w, body, more)).await;
        assert!(added.errors.is_empty(), "{:?}", added.errors);
    }
    // The change feeds look up each row written above, in the same table.
    engine.db.changes.settled().await;
    w.engine.db.changes.settled().await;

    let reads = TableReads::begin("hub_issue_comments");
    let listed = schema.execute(thread(&w)).await.data.into_json().unwrap();
    let posted: Vec<&Value> = listed["issue"]["comments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|comment| &comment["postedToHub"])
        .collect();
    assert_eq!(posted, [true, true, false]);
    let reads = reads.seen();
    assert_eq!(reads.len(), 1, "{reads:#?}");
}
