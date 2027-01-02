//! The person tool that chooses how a repository's issues are synced. The rule
//! and its refusals are the engine's (`issue_sync/setting.rs`).

use super::tools::{required, Args, Kind, Tool, Type, When};
use super::undo::UndoCall;
use super::Touched;
use crate::engine::Engine;
use crate::issue_sync::IssueSync;
use crate::services::RepoService;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use uuid::Uuid;

/// The modes a person can choose, as [`IssueSync::as_str`] writes them.
const MODES: [&str; 3] = ["off", "two_way", "inbound"];

pub(super) static TOOLS: &[Tool] = &[Tool {
    name: "set_issue_sync",
    kind: Kind::Person,
    when: When::Always,
    about: "Set how a repository's issues are synced, as \"Sync issues\" in the project dialog does. `inbound`: once the sync runs, new issues on the repository's hub become Backlog tasks, and nothing goes back to GitHub. `two_way`: as `inbound`, and tasks in a milestone become issues on the repository's hub, with their milestones; a task without a milestone is never sent. `off`: nothing comes in; tasks keep their links to their issues. Only an owner may set it, and `inbound` and `two_way` need a repository with a remote on a code hub. `list_projects` gives each repository's id and its mode now.",
    params: &[
        required("repository", Type::Text, "The repository's id."),
        required("mode", Type::OneOf(&MODES), "off, two_way or inbound."),
    ],
}];

/// Whether `tool` is one of the person tools here.
pub(super) fn offers(tool: &str) -> bool {
    TOOLS.iter().any(|offered| offered.name == tool)
}

pub(super) async fn call(
    engine: &Engine,
    user: Uuid,
    tool: &str,
    args: &Args,
    touched: &mut Touched,
) -> Result<Value> {
    match tool {
        "set_issue_sync" => set_issue_sync(engine, user, args, touched).await,
        other => bail!("no issue sync tool {other}"),
    }
}

async fn set_issue_sync(
    engine: &Engine,
    user: Uuid,
    args: &Args,
    touched: &mut Touched,
) -> Result<Value> {
    let id = args
        .id("repository")?
        .context("set_issue_sync needs repository")?;
    let mode = IssueSync::parse(args.given("mode"))?;
    let repos = RepoService::new(&engine.db);
    touched.workspace = repos.workspace_of(id).await?;
    let former = repos.issue_sync(id).await?;
    let repo = engine.set_issue_sync(user, id, mode).await?;
    if former != mode {
        touched.undo = Some(UndoCall {
            tool: "set_issue_sync",
            arguments: json!({ "repository": id, "mode": former.as_str() }),
        });
    }
    Ok(json!({ "repository": id, "name": repo.name, "issue_sync": mode.as_str() }))
}
