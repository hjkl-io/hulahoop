//! Choosing a repository's sync mode, and what stands in the way of it.

use super::IssueSync;
use crate::auth;
use crate::engine::Engine;
use crate::model::Repo;
use crate::services::RepoService;
use anyhow::{anyhow, bail, Result};
use uuid::Uuid;

impl Engine {
    /// Set how a repository's issues are synced. For an owner of its
    /// workspace. Inbound is refused while the repository has no remote its
    /// hub can read; Off is always allowed and deletes nothing.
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
        if mode == IssueSync::Inbound && !self.on_a_hub(&repo)? {
            bail!(
                "`{}` has no remote on a code hub, so it has no issues to sync.",
                repo.name
            );
        }
        repos.set_issue_sync(repo_id, mode).await?;
        repos.get(repo_id).await
    }

    /// Why a repository's issues could not be read, whatever its mode; `None`
    /// when nothing stands in the way.
    pub async fn issue_sync_problem(&self, repo: &Repo) -> Result<Option<String>> {
        let login = self.hubs.get(&repo.hub)?.login(self).await?;
        Ok(match login {
            Some(_) => None,
            None => Some("GitHub is not connected. Connect it in Connectors.".to_string()),
        })
    }

    /// Whether the repository's remote is one its hub can read.
    fn on_a_hub(&self, repo: &Repo) -> Result<bool> {
        let hub = self.hubs.get(&repo.hub)?;
        let remote = repo.remote_url.as_deref();
        Ok(remote.and_then(|url| hub.split_remote(url)).is_some())
    }
}
