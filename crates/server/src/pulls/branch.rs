//! The branch a merged pull request leaves behind, and deleting it.

use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use uuid::Uuid;

use super::gate::same_repository;
use super::reading::is_merged;
use super::{LinkedRepo, PullRequestDetail, NO_TOKEN_REASON};
use crate::engine::Engine;

impl Engine {
    /// Whether a merged pull request left its branch behind for the person to
    /// delete. Only a branch of this repository qualifies (a fork's is not
    /// theirs to remove), and only with their token, which does the deleting.
    /// A failed check hides the link rather than failing the whole page.
    pub(super) async fn branch_left(&self, repo: &LinkedRepo, pull: &Value) -> bool {
        if !is_merged(pull) || !same_repository(repo, pull) {
            return false;
        }
        let Some(branch) = pull["head"]["ref"].as_str().filter(|b| !b.is_empty()) else {
            return false;
        };
        let Ok(Some((github, _))) = self.personal_github().await else {
            return false;
        };
        match github.branch_exists(&repo.owner, &repo.name, branch).await {
            Ok(left) => left,
            Err(error) => {
                tracing::debug!(repo = %repo.full_name(), branch, "could not tell whether the branch is left: {error:#}");
                false
            }
        }
    }

    /// Deletes the branch of a merged pull request on GitHub, with the
    /// person's token, and returns the pull request as it now reads. The
    /// detail is read before the delete; afterwards the branch is gone, which
    /// is all the delete changed.
    pub async fn delete_pull_request_branch(
        &self,
        repo_id: Uuid,
        number: i64,
    ) -> Result<PullRequestDetail> {
        let repo = self
            .linked_repo(repo_id)
            .await?
            .ok_or_else(|| anyhow!("no linked GitHub repository has id {repo_id}"))?;
        let Some((github, login)) = self.personal_github().await? else {
            bail!("{NO_TOKEN_REASON}");
        };
        let read = self
            .read_detail(&github, &repo, number, Some(&login))
            .await?;
        let pull = &read.fresh.pull;
        if !is_merged(pull) {
            bail!("#{number} is not merged; its branch stays until it is");
        }
        if !same_repository(&repo, pull) {
            bail!("#{number} comes from another repository, so its branch is not yours to delete");
        }
        let branch = pull["head"]["ref"].as_str().unwrap_or_default();
        if branch.is_empty() {
            bail!("GitHub names no branch for #{number}");
        }
        github
            .delete_branch(&repo.owner, &repo.name, branch)
            .await?;
        self.detail_out(repo_id, number, read, Some(&login), false)
            .await
    }
}
