//! A task's checkout: retiring it when the task finishes, queueing its
//! cleanup and keeping it when the task comes back.

use crate::engine::*;
use crate::model::Issue;
use crate::services::{RepoService, RunnerJobService};
use std::path::PathBuf;

impl Engine {
    /// A task that just became Done or Cancelled takes no more turns, so its
    /// checkout goes: a runner job forgets the workspace in the mirror and
    /// deletes the directory, because the runner owns the checkouts. A task
    /// that is reopened before that job ran keeps its checkout. A failure to
    /// queue or drop the job costs disk space and nothing else, so it is
    /// logged, not raised into the move.
    pub(super) async fn retire_checkout_when_finished(&self, issue: &Issue, from: IssueStatus) {
        let finished = issue.status_enum().is_terminal();
        if from.is_terminal() && !finished {
            if let Err(error) = self.keep_current_checkout(issue).await {
                tracing::warn!(issue = %issue.id, %error, "could not drop the checkout cleanup");
            }
            return;
        }
        if from.is_terminal() || !finished {
            return;
        }
        if let Err(error) = self.queue_cleanup(issue, CLEANUP_FINISHED).await {
            tracing::warn!(issue = %issue.id, %error, "could not queue the checkout cleanup");
        }
    }

    /// The checkout a task with a repository works in, and the project and
    /// repository that place it. A task with no repository works in scratch
    /// directories the runner removes itself.
    async fn task_checkout(&self, issue: &Issue) -> Result<Option<(Uuid, Uuid, PathBuf)>> {
        let Some(repo_id) = issue.repo_id else {
            return Ok(None);
        };
        let project_id = match issue.project_id {
            Some(id) => id,
            None => RepoService::new(&self.db).get(repo_id).await?.project_id,
        };
        let checkout =
            contract::checkout_dir(&self.db.data_dir, &project_id.to_string(), &issue.id);
        Ok(Some((repo_id, project_id, checkout)))
    }

    /// Queue the job that deletes a task's checkout as `issue` places it.
    /// `reason` is [`CLEANUP_FINISHED`] for a task that takes no more turns, or
    /// [`CLEANUP_MOVED`] for the checkout a task left behind when it changed
    /// project. The runner derives the path from the ids again, so the payload
    /// cannot point it anywhere else.
    pub(crate) async fn queue_cleanup(&self, issue: &Issue, reason: &str) -> Result<Option<Uuid>> {
        let Some((repo_id, project_id, checkout)) = self.task_checkout(issue).await? else {
            return Ok(None);
        };
        let id = RunnerJobService::new(&self.db)
            .queue(
                repo_id,
                Some(issue.id),
                "cleanup",
                serde_json::json!({
                    "checkout": checkout,
                    "project_id": project_id,
                    "issue_id": issue.id,
                    "reason": reason,
                }),
            )
            .await?;
        Ok(Some(id))
    }

    /// Drops any queued cleanup of the checkout the task works in now: the
    /// task was reopened, or moved back to a project it left, and its next
    /// turn needs that checkout.
    pub(crate) async fn keep_current_checkout(&self, issue: &Issue) -> Result<()> {
        let Some((_, _, checkout)) = self.task_checkout(issue).await? else {
            return Ok(());
        };
        RunnerJobService::new(&self.db)
            .cancel_cleanup(issue.id, &checkout.to_string_lossy())
            .await
    }
}
