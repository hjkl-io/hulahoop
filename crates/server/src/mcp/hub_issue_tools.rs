//! What the repository's hub says about a task and its comments, as `read_task`
//! and `read_comments` show it: the issue the task is, and who outside the
//! workspace wrote which text.

use crate::engine::Engine;
use crate::model::Issue;
use crate::services::{HubIssueCommentService, HubIssueService};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

/// The task's `hub_issue` and `from_outside`: both null for a task that is no
/// hub issue, and `from_outside` null for one that someone inside wrote.
pub(super) async fn task_marks(engine: &Engine, issue: &Issue) -> Result<(Value, Value)> {
    let Some(link) = HubIssueService::new(&engine.db).of_issue(issue.id).await? else {
        return Ok((Value::Null, Value::Null));
    };
    let hub_issue = json!({
        "number": link.number,
        "url": link.url,
        "author": link.author_login,
        "created_by": link.created_by,
        "awaiting_acceptance": link.awaiting_acceptance(),
    });
    Ok((hub_issue, json!(link.from_outside())))
}

/// The hub login of whoever wrote each of these comments, by comment; one that
/// someone inside wrote is left out.
pub(super) async fn outside_comments(
    engine: &Engine,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, String>> {
    let on_hub = HubIssueCommentService::new(&engine.db)
        .of_comments(ids)
        .await?;
    Ok(on_hub
        .into_iter()
        .filter_map(|(id, map)| Some((id, map.from_outside()?.to_string())))
        .collect())
}
