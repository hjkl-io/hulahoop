//! What the repository's hub says about a task and its comments, as `read_task`
//! and `read_comments` show it: the issue the task is, and who outside the
//! workspace wrote which text. Also where a milestone is on its hubs, as
//! `list_milestones` shows it.

use crate::engine::Engine;
use crate::issue_sync::Hint;
use crate::model::Issue;
use crate::services::{HubIssueCommentService, HubIssueService, HubMilestoneService};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

/// What `read_task` says of the task's issue on the hub.
pub(super) struct TaskMarks {
    /// The issue it is; null for a task that is none.
    pub(super) hub_issue: Value,
    /// Why it is none, as `hubIssueHint` gives it; null when there is nothing
    /// to say.
    pub(super) hub_issue_hint: Value,
    /// Who outside the workspace wrote it; null for one that someone inside did.
    pub(super) from_outside: Value,
}

/// The task's `hub_issue`, `hub_issue_hint` and `from_outside`.
pub(super) async fn task_marks(engine: &Engine, issue: &Issue) -> Result<TaskMarks> {
    let Some(link) = HubIssueService::new(&engine.db).of_issue(issue.id).await? else {
        let hint = engine.hub_issue_hint(issue).await?;
        return Ok(TaskMarks {
            hub_issue: Value::Null,
            hub_issue_hint: json!(hint.map(Hint::as_str)),
            from_outside: Value::Null,
        });
    };
    let hub_issue = json!({
        "number": link.number,
        "url": link.url,
        "author": link.author_login,
        "created_by": link.created_by,
        "awaiting_acceptance": link.awaiting_acceptance(),
    });
    Ok(TaskMarks {
        hub_issue,
        hub_issue_hint: Value::Null,
        from_outside: json!(link.from_outside()),
    })
}

/// The hub milestones a milestone is, as `hubMilestones` gives them.
pub(super) async fn hub_milestones(engine: &Engine, milestone: Uuid) -> Result<Vec<Value>> {
    let links = HubMilestoneService::new(&engine.db)
        .of_milestone(milestone)
        .await?;
    Ok(links
        .into_iter()
        .map(|(link, repository)| {
            json!({ "repository": repository, "number": link.number, "url": link.url })
        })
        .collect())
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
