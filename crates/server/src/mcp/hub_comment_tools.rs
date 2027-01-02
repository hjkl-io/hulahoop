//! The person tool behind the app's "Post to GitHub": a comment on a task that
//! also goes to the task's hub issue. The rule and its refusals are the
//! engine's (`issue_sync/answer.rs`).

use super::person_tools::{task, Actor};
use super::tools::{required, Args, Kind, Tool, Type, When, TASK};
use super::Touched;
use crate::engine::Engine;
use crate::services::CommentService;
use anyhow::{bail, Result};
use serde_json::{json, Value};

pub(super) static TOOLS: &[Tool] = &[Tool {
    name: "post_comment",
    kind: Kind::Person,
    when: When::Always,
    about: "Comment on a task and post the same comment to its GitHub issue, so whoever filed it reads the answer. Refused, writing nothing, when the task has no issue, its repository's sync is off or Hulahoop may not write issues there. Cannot be undone.",
    params: &[TASK, required("body", Type::Text, "The comment.")],
}];

/// Whether `tool` is one of the person tools here.
pub(super) fn offers(tool: &str) -> bool {
    TOOLS
        .iter()
        .any(|offered| offered.name == tool && offered.kind == Kind::Person)
}

pub(super) async fn call(
    engine: &Engine,
    actor: &Actor,
    tool: &str,
    args: &Args,
    touched: &mut Touched,
) -> Result<Value> {
    if tool != "post_comment" {
        bail!("no hub comment tool {tool}");
    }
    let issue = task(engine, actor.user, args, touched).await?;
    let id = engine
        .post_comment(issue.id, actor.commenter(), args.given("body"))
        .await?;
    let comment = CommentService::new(&engine.db).get(id).await?;
    Ok(json!({ "id": id, "created_at": comment.created_at }))
}
