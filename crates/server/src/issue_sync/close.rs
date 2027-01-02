//! Finished tasks close their hub issues. It compares what the tasks say with
//! what was sent, so every way a task finishes is covered and a close the hub
//! did not take is tried again. An issue is closed once per finish: one that
//! somebody opens again on the hub stays open.

use super::poll::Round;
use super::publish::Failures;
use crate::db::now_rfc3339;
use crate::engine::Engine;
use crate::hub::{CloseAs, HubError, IssueChange};
use crate::model::Issue;
use crate::services::hub_issues::HubIssueLink;
use crate::services::{HubIssueService, IssueService};
use anyhow::{Context, Result};
use hulahoop_core::IssueStatus;
use std::collections::HashMap;
use uuid::Uuid;

/// Why the task's issue is to be closed; `None` while the task is unfinished.
fn reason(task: &Issue) -> Option<CloseAs> {
    match task.status_enum() {
        IssueStatus::Cancelled => Some(CloseAs::NotPlanned),
        IssueStatus::Done => Some(CloseAs::Completed),
        _ => task.merged_at.map(|_| CloseAs::Completed),
    }
}

impl Engine {
    /// Closes the open issue of every task that finished since its last close,
    /// and forgets the close of a task that was reopened.
    pub(super) async fn close_issues(
        &self,
        round: &Round<'_>,
        failures: &mut Failures,
    ) -> Result<()> {
        let links = HubIssueService::new(&self.db)
            .in_repo(round.repo.id)
            .await?;
        let ids: Vec<Uuid> = links.iter().map(|link| link.issue_id).collect();
        let tasks = IssueService::new(&self.db).by_ids(&ids).await?;
        let tasks: HashMap<Uuid, Issue> = tasks.into_iter().map(|task| (task.id, task)).collect();
        for link in &links {
            let Some(task) = tasks.get(&link.issue_id) else {
                continue;
            };
            match self.settle_close(round, link, task).await {
                // Deleted on the hub, which concerns this issue only.
                Err(error) if HubError::is_gone(&error) => failures.note(error),
                outcome => failures.take(outcome)?,
            }
        }
        Ok(())
    }

    async fn settle_close(
        &self,
        round: &Round<'_>,
        link: &HubIssueLink,
        task: &Issue,
    ) -> Result<()> {
        let links = HubIssueService::new(&self.db);
        match (reason(task), &link.close_sent_at) {
            (None, Some(_)) => links.set_close_sent(link.issue_id, None).await,
            (Some(_), None) if link.state == "closed" => {
                links
                    .set_close_sent(link.issue_id, Some(&now_rfc3339()))
                    .await
            }
            (Some(reason), None) => self.close_issue(round, link, task, reason).await,
            (None, None) | (Some(_), Some(_)) => Ok(()),
        }
    }

    async fn close_issue(
        &self,
        round: &Round<'_>,
        link: &HubIssueLink,
        task: &Issue,
        reason: CloseAs,
    ) -> Result<()> {
        let change = IssueChange {
            close: Some(reason),
            ..IssueChange::default()
        };
        let number = link.number;
        let closed = round
            .hub
            .change_issue(round.owner, round.name, number, &change)
            .await
            .with_context(|| format!("`{}`'s issue #{number} was not closed", task.issue_key))?;
        // With the answer's time the next read takes the close for known, and
        // does not note it on the task as news from the hub.
        HubIssueService::new(&self.db)
            .set_closed(link.issue_id, &now_rfc3339(), closed.updated_at.as_deref())
            .await
    }
}
