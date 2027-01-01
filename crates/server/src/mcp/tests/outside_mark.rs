//! `read_task` and `read_comments` say which text someone outside the
//! workspace wrote: `from_outside` is their hub login, and null otherwise.

use crate::db::now_rfc3339;
use crate::decisions::tests::{stage, Stage};
use crate::mcp::tools::{self, Kind};
use crate::mcp::{run_call, Caller, Touched};
use crate::services::tests::rows::{comment, hub_comment, hub_link};
use crate::services::{HubIssueService, IssueService, RunService};
use serde_json::{json, Value};
use uuid::Uuid;

/// What `tool` answers about the stage's task: the same to a person and to
/// the task's own run.
async fn read(stage: &Stage, tool: &str) -> Value {
    let db = &stage.engine.db;
    let person = Caller::Person {
        user: db.local_user_id().await.unwrap(),
    };
    let run = Caller::Run {
        run: Box::new(RunService::new(db).get(stage.run).await.unwrap()),
        issue: Box::new(IssueService::new(db).get(stage.issue).await.unwrap()),
    };
    let mut answers = Vec::new();
    for (caller, kind) in [(person, Kind::Person), (run, Kind::Run)] {
        let found = tools::find(kind, tool, false).unwrap_or_else(|| panic!("no tool {tool}"));
        let args = tools::validate(found, Some(&json!({ "task": "DEC-1" }))).unwrap();
        let mut touched = Touched::default();
        let answer = run_call(&stage.engine, &caller, tool, &args, &mut touched).await;
        answers.push(answer.unwrap());
    }
    let to_run = answers.pop().unwrap();
    let to_person = answers.pop().unwrap();
    assert_eq!(to_person.get("from_outside"), to_run.get("from_outside"));
    assert_eq!(to_person.get("comments"), to_run.get("comments"));
    to_person
}

async fn repo(stage: &Stage) -> Uuid {
    let task = IssueService::new(&stage.engine.db).get(stage.issue).await;
    task.unwrap().repo_id.expect("the task has a repository")
}

#[tokio::test]
async fn read_task_names_the_outsider_before_and_after_acceptance() {
    let stage = stage("mcp-outside-task").await;
    let db = &stage.engine.db;
    hub_link(db, stage.issue, repo(&stage).await, 812, "hub", true).await;

    let waiting = read(&stage, "read_task").await;
    assert_eq!(waiting["from_outside"], "octocat");
    assert_eq!(waiting["hub_issue"]["awaiting_acceptance"], true);

    let user = db.local_user_id().await.unwrap();
    let accepted = HubIssueService::new(db)
        .accept(stage.issue, user, &now_rfc3339())
        .await;
    assert!(accepted.unwrap());

    let accepted = read(&stage, "read_task").await;
    assert_eq!(accepted["from_outside"], "octocat");
    assert_eq!(accepted["hub_issue"]["awaiting_acceptance"], false);
}

#[tokio::test]
async fn read_task_answers_null_for_a_task_from_inside() {
    let unlinked = stage("mcp-outside-none").await;
    let task = read(&unlinked, "read_task").await;
    assert_eq!(task.get("from_outside"), Some(&Value::Null), "{task}");

    for (created_by, outside) in [("hub", false), ("hulahoop", true)] {
        let stage = stage("mcp-outside-inside").await;
        let repo = repo(&stage).await;
        hub_link(
            &stage.engine.db,
            stage.issue,
            repo,
            812,
            created_by,
            outside,
        )
        .await;
        let task = read(&stage, "read_task").await;
        assert_eq!(task.get("from_outside"), Some(&Value::Null), "{task}");
        assert_eq!(task["hub_issue"]["number"], 812);
    }
}

#[tokio::test]
async fn read_comments_names_the_outsider_on_their_comments_only() {
    let stage = stage("mcp-outside-comments").await;
    let db = &stage.engine.db;
    let repo = repo(&stage).await;
    let user = db.local_user_id().await.unwrap().to_string();
    let person = comment(db, stage.issue, "human", &user).await;
    let outside = hub_comment(db, stage.issue, repo, "stranger", true).await;
    let inside = hub_comment(db, stage.issue, repo, "maintainer", false).await;

    let answer = read(&stage, "read_comments").await;

    let comments = answer["comments"].as_array().unwrap();
    for (id, expected) in [
        (person, Value::Null),
        (outside, json!("stranger")),
        (inside, Value::Null),
    ] {
        let found = comments.iter().find(|c| c["id"] == json!(id)).unwrap();
        assert_eq!(found.get("from_outside"), Some(&expected), "{found}");
    }
}
