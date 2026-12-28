//! What the runner reports and asks for: jobs, heartbeats, events and a run's
//! completion, and what a completed turn sets off.

use super::*;
use crate::db;
use crate::services::{RepoService, RunService, SettingService};

mod after_turn;
mod completion;
mod jobs;
mod pull_request;

impl Engine {
    /// Keeps a run alive and answers with its status, so a runner still
    /// working on a run the server has cancelled or declared dead stops it. A
    /// pid or pgid of zero says the agent has exited: a cancel must not
    /// signal a group whose number the system may since have handed out
    /// again.
    pub async fn heartbeat(
        &self,
        run_id: Uuid,
        pid: Option<i64>,
        pgid: Option<i64>,
    ) -> Result<Option<String>> {
        RunService::new(&self.db)
            .heartbeat(run_id, pid, pgid)
            .await?;
        Ok(RunService::new(&self.db)
            .find(run_id)
            .await?
            .map(|run| run.status))
    }

    /// Store an event a runner streamed. A `first_words` event may also post
    /// the agent's reply; a failure there is logged, never the runner's.
    pub async fn append_event(
        &self,
        run_id: Uuid,
        kind: &str,
        payload: serde_json::Value,
    ) -> Result<()> {
        RunService::new(&self.db)
            .append_event(run_id, kind, &payload.to_string())
            .await?;
        if kind == "first_words" {
            if let Err(error) = self.first_words_said(run_id, &payload).await {
                tracing::warn!(%run_id, "posting the agent's first words: {error:#}");
            }
        }
        Ok(())
    }

    /// Whether `run` was created before the server that dropped the text
    /// markers first started: an old runner may still be finishing it, and
    /// what that runner read from the closing message is honoured once.
    async fn legacy_marker_run(&self, run: &Run) -> Result<bool> {
        let cutover = SettingService::new(&self.db)
            .get("marker_cutover_at")
            .await?;
        let created = RunService::new(&self.db).created_at(run.id).await?;
        let parse = |at: &str| chrono::DateTime::parse_from_rfc3339(at).ok();
        Ok(
            match (
                cutover.as_deref().and_then(parse),
                created.as_deref().and_then(parse),
            ) {
                (Some(cutover), Some(created)) => created < cutover,
                _ => false,
            },
        )
    }

    /// Records the instant this server, which reads no text markers, first
    /// started. Kept for one release; see `legacy_marker_run`.
    pub async fn record_marker_cutover(&self) -> Result<()> {
        SettingService::new(&self.db)
            .set_if_absent("marker_cutover_at", &db::now_rfc3339())
            .await
    }

    /// The files a run's approval has to acknowledge when its diff changes
    /// them: the ones the runner says define the repository's environment,
    /// and the ones its recorded commands name. A run with no repository has
    /// only the former, which a repo-less runner leaves empty.
    pub(super) async fn gated_files(
        &self,
        repo_id: Option<Uuid>,
        environment_files: &[String],
    ) -> Result<Vec<String>> {
        let mut gated = environment_files.to_vec();
        if let Some(repo_id) = repo_id {
            if let Some(repo) = RepoService::new(&self.db).find(repo_id).await? {
                gated.extend(repo.gated_files());
            }
        }
        Ok(gated)
    }
}
