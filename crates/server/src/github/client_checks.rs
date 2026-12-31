//! What [`Github`] asks about a commit's checks: check runs, their
//! annotations and the older commit statuses.

use super::client::{Github, PAGE_SIZE};
use super::read::{checks_of, note_of};
use crate::hub::HubChecks;
use anyhow::Result;
use hulahoop_core::runspec::CheckAnnotation;

impl Github {
    /// Everything reported against a commit, check runs and commit statuses
    /// alike.
    pub async fn checks(&self, owner: &str, repo: &str, sha: &str) -> Result<HubChecks> {
        let (runs, combined) = futures::try_join!(
            self.check_runs(owner, repo, sha),
            self.combined_status(owner, repo, sha),
        )?;
        Ok(checks_of(&runs, &combined))
    }

    /// What a check run reported line by line, such as a code scanning rule and
    /// its message.
    pub async fn check_notes(
        &self,
        owner: &str,
        repo: &str,
        check_id: i64,
    ) -> Result<Vec<CheckAnnotation>> {
        let notes = self
            .list(
                &format!("/repos/{owner}/{repo}/check-runs/{check_id}/annotations"),
                &[],
                None,
                2,
            )
            .await?;
        Ok(notes.iter().map(note_of).collect())
    }

    /// The check runs reported against a commit.
    pub async fn check_runs(
        &self,
        owner: &str,
        repo: &str,
        sha: &str,
    ) -> Result<Vec<serde_json::Value>> {
        self.list(
            &format!("/repos/{owner}/{repo}/commits/{sha}/check-runs"),
            &[],
            Some("check_runs"),
            5,
        )
        .await
    }

    /// The older commit-status API, folded into one state by GitHub. A commit
    /// nobody reported on answers `pending` with no statuses at all.
    pub async fn combined_status(
        &self,
        owner: &str,
        repo: &str,
        sha: &str,
    ) -> Result<serde_json::Value> {
        self.get(
            &format!("/repos/{owner}/{repo}/commits/{sha}/status"),
            &[("per_page", PAGE_SIZE.to_string())],
        )
        .await
    }
}
