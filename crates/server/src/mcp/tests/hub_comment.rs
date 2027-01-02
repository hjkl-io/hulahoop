//! `post_comment`: a comment on a task that also goes to its hub issue. Lumi
//! posts only when a person asks for it in the conversation, a run never.

use crate::hub::tests::memory_world::{memory_world, MemoryWorld};
use crate::issue_sync::IssueSync;
use crate::lumi::LUMI_PROMPT;
use crate::mcp::effects::ASKED_ONLY;
use crate::mcp::lumi_caller::{LumiAsk, Origin};
use crate::mcp::tools::{self, Kind};
use crate::mcp::{run_call, Caller, Touched};
use crate::model::Comment;
use crate::services::CommentService;
use anyhow::Result;
use serde_json::{json, Value};
use uuid::Uuid;

const DOCS: &str = include_str!("../../../../../docs/MCP.md");
const ANSWER: &str = "Fixed in the next release.";

async fn user(w: &MemoryWorld) -> Uuid {
    w.engine.db.local_user_id().await.unwrap()
}

async fn person(w: &MemoryWorld) -> Caller {
    Caller::Person {
        user: user(w).await,
    }
}

async fn lumi(w: &MemoryWorld, origin: Origin) -> Caller {
    Caller::Lumi {
        user: user(w).await,
        ask: LumiAsk {
            job: Uuid::now_v7(),
            workspace: w.task().await.workspace_id,
            origin,
        },
    }
}

/// `caller` calls `tool` on the world's task, with these arguments beside it.
async fn call(w: &MemoryWorld, caller: &Caller, tool: &str, mut arguments: Value) -> Result<Value> {
    arguments["task"] = json!(w.task().await.issue_key);
    let found =
        tools::find(Kind::Person, tool, false).unwrap_or_else(|| panic!("{tool} is a person tool"));
    let args = tools::validate(found, Some(&arguments)).unwrap();
    let mut touched = Touched::default();
    let result = run_call(&w.engine, caller, tool, &args, &mut touched).await;
    assert!(touched.undo.is_none(), "{tool} offers no undo");
    result
}

async fn post(w: &MemoryWorld, caller: &Caller) -> Result<Value> {
    call(w, caller, "post_comment", json!({ "body": ANSWER })).await
}

/// The task's comments that hold the answer.
async fn answers(w: &MemoryWorld) -> Vec<Comment> {
    let service = CommentService::new(&w.engine.db);
    let mut comments = service.thread(w.issue, false).await.unwrap();
    comments.retain(|comment| comment.body == ANSWER);
    comments
}

fn on_hub(w: &MemoryWorld) -> Vec<String> {
    let comments = w.hub.issue_comments(8).into_iter();
    comments.map(|comment| comment.body).collect()
}

#[tokio::test]
async fn a_persons_call_posts_their_comment() {
    let w = memory_world().await;
    w.link_task().await;
    let result = post(&w, &person(&w).await).await.unwrap();

    let stored = answers(&w).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].author_type, "human");
    assert_eq!(stored[0].author_id, Some(user(&w).await.to_string()));
    let keys: Vec<&String> = result.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 2, "{result}");
    assert_eq!(result["id"], json!(stored[0].id));
    assert!(result["created_at"].is_string(), "{result}");

    let posted = on_hub(&w);
    assert_eq!(posted.len(), 1);
    assert!(posted[0].starts_with(&format!("{ANSWER}\n\n— ")));
    assert!(posted[0].ends_with(", via Hulahoop"));
}

#[tokio::test]
async fn lumi_posts_as_lumi_when_asked_in_the_conversation() {
    let w = memory_world().await;
    w.link_task().await;
    post(&w, &lumi(&w, Origin::Conversation).await)
        .await
        .unwrap();
    let stored = answers(&w).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].author_type, "server");
    assert_eq!(stored[0].author_id.as_deref(), Some("lumi"));
    assert_eq!(on_hub(&w), [format!("{ANSWER}\n\n— Lumi, via Hulahoop")]);
}

#[tokio::test]
async fn lumi_of_a_routine_posts_nothing() {
    let w = memory_world().await;
    w.link_task().await;
    let refused = post(&w, &lumi(&w, Origin::Routine).await).await;
    assert_eq!(format!("{:#}", refused.unwrap_err()), ASKED_ONLY);
    assert_eq!(answers(&w).await.len(), 0);
    assert_eq!(on_hub(&w), [""; 0]);
}

#[tokio::test]
async fn a_refusal_is_the_engines() {
    let w = memory_world().await;
    let refused = post(&w, &person(&w).await).await.unwrap_err();
    assert_eq!(
        format!("{refused:#}"),
        format!(
            "`{}` has no GitHub issue, so there is nowhere to post this.",
            w.task().await.issue_key
        )
    );
    assert_eq!(answers(&w).await.len(), 0);
}

#[tokio::test]
async fn the_plain_comment_tool_posts_nothing() {
    let w = memory_world().await;
    w.link_task().await;
    let user = person(&w).await;
    let found = tools::find(Kind::Person, "comment", false).expect("a person tool");
    let asked = json!({ "task": w.task().await.issue_key, "body": ANSWER });
    let args = tools::validate(found, Some(&asked)).unwrap();
    let mut touched = Touched::default();
    run_call(&w.engine, &user, "comment", &args, &mut touched)
        .await
        .unwrap();
    assert_eq!(answers(&w).await.len(), 1);
    assert_eq!(on_hub(&w), [""; 0]);
}

#[test]
fn no_run_is_offered_it() {
    assert!(tools::find(Kind::Person, "post_comment", false).is_some());
    for choosing in [false, true] {
        assert!(tools::find(Kind::Run, "post_comment", choosing).is_none());
    }
}

#[test]
fn lumis_prompt_names_it() {
    assert!(LUMI_PROMPT.contains("`post_comment`"));
}

#[test]
fn the_docs_give_its_refusals_and_what_is_read() {
    let row = DOCS
        .lines()
        .find(|line| line.starts_with("| `post_comment` |"))
        .expect("a row under the person tools");
    for sentence in [
        "a comment needs words",
        "has no GitHub issue, so there is nowhere to post this.",
        "so nothing is posted there.",
        "The comment was not posted to GitHub, and was not stored here",
        "annot be undone",
    ] {
        assert!(row.contains(sentence), "{sentence}: {row}");
    }
    for key in ["\"posted_to_hub\"", "\"can_post\""] {
        assert!(DOCS.contains(key), "a result line names {key}");
    }
}

#[tokio::test]
async fn read_comments_says_which_comments_were_posted() {
    let w = memory_world().await;
    w.link_task().await;
    let caller = person(&w).await;
    let posted = post(&w, &caller).await.unwrap()["id"].clone();
    let plain = w
        .engine
        .human_comment(w.issue, Some(user(&w).await), "Between us.")
        .await
        .unwrap();
    let read = call(&w, &caller, "read_comments", json!({})).await.unwrap();
    for (id, on_hub) in [(posted, true), (json!(plain), false)] {
        let comments = read["comments"].as_array().unwrap();
        let found = comments.iter().find(|c| c["id"] == id).unwrap();
        assert_eq!(found.get("posted_to_hub"), Some(&json!(on_hub)), "{found}");
        assert_eq!(found.get("from_outside"), Some(&Value::Null), "{found}");
    }
}

#[tokio::test]
async fn read_task_says_whether_it_can_post() {
    let w = memory_world().await;
    w.link_task().await;
    let caller = person(&w).await;
    for (mode, can) in [
        (IssueSync::Inbound, true),
        (IssueSync::TwoWay, true),
        (IssueSync::Off, false),
    ] {
        let owner = user(&w).await;
        w.engine.set_issue_sync(owner, w.repo, mode).await.unwrap();
        let read = call(&w, &caller, "read_task", json!({})).await.unwrap();
        assert_eq!(read["hub_issue"]["can_post"], json!(can), "{mode:?}");
    }
}
