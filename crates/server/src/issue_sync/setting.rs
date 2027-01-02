//! Choosing a repository's sync mode, and what stands in the way of it.

use super::poll::WRITE_DENIED;
use super::IssueSync;
use crate::auth;
use crate::db::now_rfc3339;
use crate::engine::Engine;
use crate::model::Repo;
use crate::services::{HubIssueSyncService, RepoService};
use anyhow::{anyhow, bail, Result};
use uuid::Uuid;

impl Engine {
    /// Set how a repository's issues are synced. For an owner of its
    /// workspace. Inbound and Two-way are refused while the repository has no
    /// remote its hub can read, and wake the poll; the first time, they also
    /// begin the sync. Off is always allowed and deletes nothing.
    pub async fn set_issue_sync(&self, by: Uuid, repo_id: Uuid, mode: IssueSync) -> Result<Repo> {
        let repos = RepoService::new(&self.db);
        let repo = repos.get(repo_id).await?;
        let workspace = repos
            .workspace_of(repo_id)
            .await?
            .ok_or_else(|| anyhow!("repository {repo_id} not found"))?;
        if let Err(refused) = auth::require_owner(&self.db, by, workspace).await {
            bail!("{}", auth::describe(&refused));
        }
        if mode != IssueSync::Off && !self.on_a_hub(&repo)? {
            bail!(
                "`{}` has no remote on a code hub, so it has no issues to sync.",
                repo.name
            );
        }
        repos.set_issue_sync(repo_id, mode).await?;
        if mode != IssueSync::Off {
            HubIssueSyncService::new(&self.db)
                .begin(repo_id, &now_rfc3339())
                .await?;
            self.issue_sync.wake.notify_one();
        }
        repos.get(repo_id).await
    }

    /// Why a repository's issues could not be synced: that its hub is not
    /// connected, whatever its mode, or unless it is Off what the last round of
    /// the poll met. `None` when nothing stands in the way.
    pub async fn issue_sync_problem(&self, repo: &Repo) -> Result<Option<String>> {
        let login = self.hubs.get(&repo.hub)?.login(self).await?;
        if login.is_none() {
            return Ok(Some(
                "GitHub is not connected. Connect it in Connectors.".to_string(),
            ));
        }
        if RepoService::new(&self.db).issue_sync(repo.id).await? == IssueSync::Off {
            return Ok(None);
        }
        let sync = HubIssueSyncService::new(&self.db).get(repo.id).await?;
        Ok(sync.and_then(|sync| sync.problem))
    }

    /// The word for what [`Self::issue_sync_problem`] says: `issues_write` when
    /// Hulahoop may not write issues, `None` for any other problem or none.
    pub async fn issue_sync_problem_kind(&self, repo: &Repo) -> Result<Option<&'static str>> {
        let problem = self.issue_sync_problem(repo).await?;
        Ok(problem
            .filter(|sentence| sentence.starts_with(WRITE_DENIED))
            .map(|_| "issues_write"))
    }

    /// Whether the repository's remote is one its hub can read.
    fn on_a_hub(&self, repo: &Repo) -> Result<bool> {
        let hub = self.hubs.get(&repo.hub)?;
        let remote = repo.remote_url.as_deref();
        Ok(remote.and_then(|url| hub.split_remote(url)).is_some())
    }
}
