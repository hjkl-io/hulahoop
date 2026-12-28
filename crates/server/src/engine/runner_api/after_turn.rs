//! After a turn: the run cap, the hand back for a rework, the handover to
//! the next agent or status, the published head, and a handover that stalled.

use crate::engine::*;
use crate::services::runs::DiffSize;
use crate::services::{AgentService, IssueService, ReviewService, RunService};

impl Engine {
    /// Runs the task has used since a person last allowed more. Failed runs
    /// count, across every agent, but a run cancelled by a person or lost to the
    /// runner or the server was not an attempt at the work and does not.
    pub async fn runs_since_cap(&self, issue: &Issue) -> Result<i64> {
        RunService::new(&self.db)
            .attempts_since(issue.id, &cap_cleared_since(issue))
            .await
    }

    /// The runs `runs_since_cap` leaves out: `(cancelled by a person, lost to the
    /// runner or the server)`. A cancelled run counts as cancelled only.
    pub async fn runs_excluded_from_cap(&self, issue: &Issue) -> Result<(i64, i64)> {
        RunService::new(&self.db)
            .not_attempts_since(issue.id, &cap_cleared_since(issue))
            .await
    }

    /// A person allows another round of runs. The count starts again, and the
    /// agent the workflow was waiting on starts now instead of on the next
    /// event, which may never come.
    pub async fn clear_run_cap(&self, issue_id: Uuid) -> Result<Issue> {
        IssueService::new(&self.db).clear_run_cap(issue_id).await?;
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        Box::pin(self.dispatch_if_agent_owns(&issue)).await?;
        IssueService::new(&self.db).get(issue_id).await
    }

    /// A review asked for changes: everybody in the status is owed a turn again,
    /// in the document's order, and the first of them starts now.
    pub(in crate::engine) async fn hand_back_for_rework(&self, issue_id: Uuid) -> Result<()> {
        self.restore_turn_order(issue_id).await?;
        IssueService::new(&self.db)
            .clear_turn_served(issue_id)
            .await?;
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        if let Err(error) = Box::pin(self.dispatch_if_agent_owns(&issue)).await {
            let _ = self
                .comment(
                    issue_id,
                    hulahoop_core::AuthorType::Server,
                    None,
                    &format!(
                        "the review asked for changes, but the rework could not start: {error}"
                    ),
                    false,
                )
                .await;
        }
        Ok(())
    }

    /// What happens when a turn is spent and the work is not blocked: the status
    /// hands over to the next agent it names, or to the first move the document
    /// declares out of it. A handover into review is what earns a pull request,
    /// and the reviewer is shown the run that put it there.
    /// [`Engine::agent_after_turn`] predicts whom this starts and
    /// [`Engine::status_after_turn`] where the task ends up; change all three
    /// together.
    pub(in crate::engine) async fn advance_after_turn(
        &self,
        issue_id: Uuid,
        agent_id: Uuid,
    ) -> Result<()> {
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        let _ = self.mark_served(&issue, agent_id).await;
        // A planning turn on a parent hands over to nobody: its status
        // follows from its sub-tasks.
        if self.is_parent(issue_id).await? {
            self.follow_family(issue_id).await;
            return Ok(());
        }
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        if let Some(next) = self.next_turn_agent(&issue).await? {
            if let Err(error) = Box::pin(self.dispatch_if_agent_owns(&issue)).await {
                let _ = self
                    .comment(
                        issue.id,
                        hulahoop_core::AuthorType::Server,
                        None,
                        &format!("the next agent could not start: {error}"),
                        false,
                    )
                    .await;
                return Ok(());
            }
            self.block_if_stalled(issue_id, agent_id, &next).await?;
            return Ok(());
        }
        let target = self
            .workflow_handoff(issue.workspace_id, issue.status_enum())
            .await?
            .unwrap_or(IssueStatus::InReview);
        if target == IssueStatus::InReview {
            // A repo-less task publishes no heads; its newest finished turn is
            // the work a reviewer reads.
            IssueService::new(&self.db)
                .point_at_newest_run(issue_id, issue.repo_id.is_some())
                .await?;
        }
        // Moving into In review opens the pull request (`move_to`).
        self.move_to(issue_id, target).await?;
        Ok(())
    }

    /// A handover that started nobody leaves the task idle in a status agents
    /// own, with nothing on the board to say so. Waiting helps nobody, so the
    /// task goes to a person with the reason. The usual case: a rework that
    /// changed nothing, handing the reviewer the head it already judged.
    /// Records the work a turn published as the task's newest head.
    pub(in crate::engine) async fn publish_head(
        &self,
        issue: &Issue,
        run: &Run,
        commit: Option<&str>,
        size: Option<DiffSize>,
    ) -> Result<()> {
        if commit.is_some() {
            let bookmark = format!("issue/{}/head/{}", issue.id, run.attempt);
            // The revision is what the reviewer and the pull request point at, so
            // it is recorded with the bookmark that names it. A turn that changed
            // nothing published nothing, and its base stays the head the work is
            // actually on.
            RunService::new(&self.db)
                .set_head(run.id, &bookmark, commit)
                .await?;
            if let Some(size) = size {
                RunService::new(&self.db)
                    .set_diff_size(run.id, size)
                    .await?;
            }
            // An open pull request follows the work: a rework that publishes a new
            // head pushes it there, so what a person reads and merges is never an
            // older version.
            let issue = IssueService::new(&self.db).get(issue.id).await?;
            if issue.pr_number.is_some() {
                self.ensure_pull_request(&issue).await?;
            }
        }
        // The newest work is what the next reviewer judges and what a pull request
        // shows. Without this the task keeps pointing at the head from its last
        // trip through review: the reviewer would judge stale work, or be held
        // back as having judged it.
        if commit.is_some() || issue.repo_id.is_none() {
            IssueService::new(&self.db)
                .set_current_run(issue.id, run.id)
                .await?;
        }
        Ok(())
    }

    pub(in crate::engine) async fn block_if_stalled(
        &self,
        issue_id: Uuid,
        agent_id: Uuid,
        next: &str,
    ) -> Result<()> {
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        if issue.status_enum() == IssueStatus::Blocked || issue.status_enum().is_terminal() {
            return Ok(());
        }
        let live = RunService::new(&self.db).live_on(issue_id).await?;
        if live.is_some() {
            return Ok(());
        }
        let finished = AgentService::new(&self.db)
            .find(agent_id)
            .await?
            .map(|agent| agent.name)
            .unwrap_or_else(|| "The last agent".to_string());
        let next = next.trim().trim_start_matches('@');
        let judged = match (
            issue.current_run_id,
            self.agent_for_name(issue.workspace_id, Some(next)).await?,
        ) {
            (Some(head), Some(judge)) => {
                ReviewService::new(&self.db)
                    .verdict_by_agent(head, judge)
                    .await?
            }
            _ => None,
        };
        let reason = match judged.as_deref() {
            Some("changes_requested") => format!(
                "{finished} finished without changing the work {next} already reviewed, so {next} has nothing new to judge and its change request is still open."
            ),
            Some(_) => format!(
                "{finished} finished without changing the work {next} already reviewed, so {next} has nothing new to judge."
            ),
            None => format!("The workflow names {next} next, but no turn started."),
        };
        self.comment(
            issue_id,
            hulahoop_core::AuthorType::Server,
            None,
            &format!("{reason} Somebody has to look at it."),
            // Pinned, so the blocked task shows why it stopped instead of
            // waiting on a question nobody asked.
            true,
        )
        .await?;
        self.move_to(issue_id, IssueStatus::Blocked).await?;
        Ok(())
    }
}
