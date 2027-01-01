//! The hub issue a task is, as `read_task` shows it.

use crate::engine::Engine;
use crate::model::Issue;
use crate::services::HubIssueService;
use anyhow::Result;
use serde_json::{json, Value};

/// The task's `hub_issue`: null for a task that is no hub issue.
pub(super) async fn hub_issue_json(engine: &Engine, issue: &Issue) -> Result<Value> {
    let Some(link) = HubIssueService::new(&engine.db).of_issue(issue.id).await? else {
        return Ok(Value::Null);
    };
    Ok(json!({
        "number": link.number,
        "url": link.url,
        "author": link.author_login,
        "created_by": link.created_by,
        "awaiting_acceptance": link.awaiting_acceptance(),
    }))
}
