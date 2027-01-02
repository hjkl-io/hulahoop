//! `read_task` names the hub issue a task is, and `update_task` leaves the
//! text of a task the hub created to the hub.

use crate::decisions::tests::{stage, Stage};
use crate::mcp::tools::{self, Kind};
use crate::mcp::{run_call, Caller, Touched};
use crate::services::tests::rows::hub_link;
use crate::services::IssueService;
use anyhow::Result;
use serde_json::{json, Value};

/// A person calls `tool` on the stage's task.
async fn call(stage: &Stage, tool: &str, arguments: &Value) -> (Result<Value>, Touched) {
    let caller = Caller::Person {
        user: stage.engine.db.local_user_id().await.unwrap(),
    };
    let found =
        tools::find(Kind::Person, tool, false).unwrap_or_else(|| panic!("{tool} is a person tool"));
    let args = tools::validate(found, Some(arguments)).unwrap();
    let mut touched = Touched::default();
    let result = run_call(&stage.engine, &caller, tool, &args, &mut touched).await;
    (result, touched)
}

/// Ties the stage's task to hub issue 812.
async fn link(stage: &Stage, created_by: &str, outside: bool) {
    let db = &stage.engine.db;
    let task = IssueService::new(db).get(stage.issue).await.unwrap();
    let repo = task.repo_id.expect("the stage's task has a repository");
    hub_link(db, stage.issue, repo, 812, created_by, outside).await;
}

#[tokio::test]
async fn read_task_answers_the_hub_issue_or_null() {
    let stage = stage("mcp-hub-issue").await;
    let asked = json!({ "task": "DEC-1" });
    let unlinked = call(&stage, "read_task", &asked).await.0.unwrap();
    assert_eq!(
        unlinked.get("hub_issue"),
        Some(&Value::Null),
        "the key is there for a task that is no hub issue"
    );

    link(&stage, "hub", true).await;
    let linked = call(&stage, "read_task", &asked).await.0.unwrap();
    assert_eq!(
        linked["hub_issue"],
        json!({
            "number": 812,
            "url": "https://github.com/acme/widgets/issues/812",
            "author": "octocat",
            "created_by": "hub",
            "awaiting_acceptance": true,
            "can_post": false,
        })
    );
}

#[tokio::test]
async fn update_task_refuses_the_text_of_a_task_the_hub_created() {
    let stage = stage("mcp-hub-owned").await;
    link(&stage, "hub", false).await;
    let before = IssueService::new(&stage.engine.db)
        .get(stage.issue)
        .await
        .unwrap();
    for change in [
        json!({ "task": "DEC-1", "title": "Mine" }),
        json!({ "task": "DEC-1", "body": "Mine." }),
    ] {
        let (refused, touched) = call(&stage, "update_task", &change).await;
        assert_eq!(
            format!("{:#}", refused.unwrap_err()),
            "`DEC-1`'s title and description come from GitHub issue #812. Edit them there."
        );
        assert!(touched.undo.is_none(), "nothing changed");
    }
    let after = IssueService::new(&stage.engine.db)
        .get(stage.issue)
        .await
        .unwrap();
    assert_eq!((after.title, after.body), (before.title, before.body));
}

#[tokio::test]
async fn update_task_still_edits_a_task_published_to_the_hub() {
    let stage = stage("mcp-hub-published").await;
    link(&stage, "hulahoop", false).await;
    let change = json!({ "task": "DEC-1", "title": "Mine" });
    let (changed, _) = call(&stage, "update_task", &change).await;
    assert_eq!(changed.unwrap()["title"], "Mine");
}
