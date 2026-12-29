//! Tasks: reading them, moving them through the workflow, deciding whose turn it
//! is, their checkout and their comments.

use super::*;
use crate::model::Issue;
use crate::services::{IssueService, RunService};

mod checkouts;
mod comments;
mod moves;
mod owed_turns;
mod transitions;

impl Engine {
    /// Fill the turn queue for the status a task just entered.
    ///
    /// The document names the team; nothing starts until the queue exists, and the
    /// order in `Users:` *is* the order of turns.
    pub(super) async fn reset_turns(&self, issue_id: Uuid, status: IssueStatus) -> Result<()> {
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        let agents = self.turn_agents(issue.workspace_id, status).await?;
        IssueService::new(&self.db)
            .start_turns(issue_id, &serde_json::json!(agents).to_string())
            .await
    }

    /// The run under review: the one a status handed over when there is one,
    /// otherwise the newest finished run that published a head. A second turn in
    /// a status reads the work of the turn before it, which is the point of a team
    /// in a column.
    ///
    /// A task with no repository publishes no heads, so its work is the newest
    /// finished turn other than the one doing the judging (`judging`).
    pub async fn run_under_review(&self, issue: &Issue, judging: Option<Uuid>) -> Result<Uuid> {
        if let Some(id) = issue.current_run_id.filter(|id| Some(*id) != judging) {
            return Ok(id);
        }
        RunService::new(&self.db)
            .newest_succeeded(issue.id, issue.repo_id.is_some(), judging)
            .await?
            .ok_or_else(|| anyhow!("there is no finished run on this issue to review yet"))
    }

    /// Record that an agent has had its turn in the current status.
    pub(super) async fn mark_served(&self, issue: &Issue, agent_id: Uuid) -> Result<()> {
        let mut served: Vec<String> = serde_json::from_str(&issue.turn_served).unwrap_or_default();
        let id = agent_id.to_string();
        if !served.contains(&id) {
            served.push(id);
        }
        IssueService::new(&self.db)
            .set_turn_served(issue.id, &serde_json::json!(served).to_string())
            .await
    }
}
