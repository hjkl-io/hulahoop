//! Completing a runner job, and what each kind of job changes.

use crate::engine::fetch_history;
use crate::engine::*;
use crate::services::{AgentService, IssueService, RepoService, RunnerJobService};
use sea_orm::TransactionTrait;

impl Engine {
    /// Records what a runner job reported and applies what its kind changes: a
    /// fetch moves the repository's base revision, a pull request job stores the
    /// number it opened, and so on. A cleanup has nothing to record.
    pub async fn complete_job(
        &self,
        job_id: Uuid,
        payload: serde_json::Value,
        error: Option<String>,
    ) -> Result<()> {
        let job = RunnerJobService::new(&self.db).get(job_id).await?;

        let status = if error.is_some() {
            "failed"
        } else {
            "succeeded"
        };
        let tx = self.db.orm.begin().await?;
        let stored = fetch_history::stored_result(&job.kind, &payload);
        let finished =
            RunnerJobService::finish_in(&tx, job_id, status, &stored, error.as_deref()).await?;
        if !finished {
            return Ok(());
        }
        if job.kind == "lumi" {
            let job_payload: serde_json::Value =
                serde_json::from_str(&job.payload).unwrap_or(serde_json::Value::Null);
            self.lumi_complete(job_id, &job_payload, &payload, error.as_deref(), &tx)
                .await?;
        }
        tx.commit().await?;

        match job.kind.as_str() {
            "fetch" => {
                if let Some(job_repo) = job.repo_id {
                    self.after_fetch(job_repo, &payload).await?;
                }
            }
            "land" => self.landed(&job, &payload, error.as_deref()).await?,
            "preflight" => {
                if let (Some(agent_id), Some(ok), Some(detail), Some(job_repo)) = (
                    payload
                        .get("agent_id")
                        .and_then(|v| v.as_str())
                        .and_then(|raw| Uuid::parse_str(raw).ok()),
                    payload.get("ok").and_then(|v| v.as_bool()),
                    payload.get("detail").and_then(|v| v.as_str()),
                    job.repo_id,
                ) {
                    AgentService::new(&self.db)
                        .record_preflight(agent_id, job_repo, ok, detail)
                        .await?;
                    // A task that was waiting on this probe can start now. Without
                    // this, an agent saved a minute after a task was planned leaves
                    // that task sitting in a status it is supposed to work.
                    if ok {
                        self.retry_owed_turns(job_repo, agent_id).await?;
                    }
                }
            }
            "open_pr" | "review_pr" | "watch_checks" if error.is_some() => {
                let error = error.as_deref().unwrap_or_default();
                if let (Some(issue_id), Some(body)) =
                    (job.issue_id, failed_github_job_comment(&job.kind, error))
                {
                    self.comment(
                        issue_id,
                        hulahoop_core::AuthorType::Server,
                        None,
                        &body,
                        false,
                    )
                    .await?;
                }
                if job.kind == "open_pr" {
                    self.request_pull_sync(job.repo_id);
                }
            }
            "open_pr" => {
                // The pull request exists on GitHub's side, so its number comes back
                // from the runner: without it the task cannot link the pull request a
                // person reads, and a merge has to fall back to the run's own head.
                if let (Some(number), Some(issue_id)) = (
                    payload.get("pr_number").and_then(|v| v.as_i64()),
                    job.issue_id,
                ) {
                    let before = IssueService::new(&self.db).get(issue_id).await?.pr_number;
                    IssueService::new(&self.db)
                        .set_pull_request(
                            issue_id,
                            number,
                            payload.get("pr_url").and_then(|v| v.as_str()),
                            payload.get("pr_branch").and_then(|v| v.as_str()),
                        )
                        .await?;
                    // A rework pushes to the same pull request; only a new one
                    // is news worth a comment.
                    if before != Some(number) {
                        let run_id = payload
                            .get("run_id")
                            .and_then(|v| v.as_str())
                            .and_then(|raw| Uuid::parse_str(raw).ok());
                        let url = payload.get("pr_url").and_then(|v| v.as_str());
                        self.announce_pull_request(issue_id, run_id, number, url)
                            .await?;
                    } else if let Some(repo_id) = job.repo_id {
                        // The rework answers whoever asked for changes; GitHub
                        // keeps their request in force until they review again.
                        if let Err(error) = self.ask_for_review_again(repo_id, number).await {
                            tracing::warn!(%issue_id, number, "asking for review again: {error:#}");
                        }
                    }
                    let issue = IssueService::new(&self.db).get(issue_id).await?;
                    self.ensure_pull_request(&issue).await?;
                }
                // The pull request list should show the new or updated pull
                // request without waiting for the next scheduled sync.
                self.request_pull_sync(job.repo_id);
            }
            _ => {}
        }
        Ok(())
    }

    /// Records how a landing (a merge without a pull request) went. Once the
    /// remote has the merged head it becomes the repository's base, so the next
    /// task starts on top of it. A landing that failed leaves the base where it
    /// was and says why on the task, since the merge is then only in Hulahoop.
    async fn landed(
        &self,
        job: &RunnerJob,
        payload: &serde_json::Value,
        error: Option<&str>,
    ) -> Result<()> {
        let revision = payload.get("base_revision").and_then(|v| v.as_str());
        match (error, revision, job.repo_id) {
            (None, Some(revision), Some(repo_id)) => {
                RepoService::new(&self.db)
                    .set_base_revision(repo_id, revision)
                    .await?;
            }
            _ => {
                if let Some(issue_id) = job.issue_id {
                    let reason = error.unwrap_or("the runner reported no landed revision");
                    let mut body = format!(
                        "The merge could not be pushed to the repository: {reason}. \
                         The base branch there is unchanged; land the work by hand or rework the task."
                    );
                    if let Some(note) = error.and_then(missing_permission_note) {
                        body.push(' ');
                        body.push_str(&note);
                    }
                    self.comment(
                        issue_id,
                        hulahoop_core::AuthorType::Server,
                        None,
                        &body,
                        false,
                    )
                    .await?;
                }
            }
        }
        Ok(())
    }
}
