//! GitHub as a kind of hub: its name, its remotes, its client, and the stored
//! App as Hulahoop's own login there.

use super::releases::installation_grants_at;
use super::{
    agent_token_at, can_sign, installation_token_at, level_rank, list_repositories, mint_token,
    split_remote, Github, StoredApp, TokenScope, PROVIDER,
};
use crate::connectors::KIND_GITHUB_APP;
use crate::engine::Engine;
use crate::hub::{http_client, Hub, HubKind, HubLogin, HubRepo, TokenUse};
use anyhow::Result;
use async_trait::async_trait;
use std::sync::Arc;

/// A client for `token` on the engine's GitHub API base, sharing the one HTTP
/// client the engine keeps.
pub(crate) fn client(engine: &Engine, token: &str) -> Github {
    Github::new(engine.github_cache.http(), &engine.github_api, token)
}

/// GitHub, as the registry of hubs holds it.
pub struct GithubKind;

#[async_trait]
impl HubKind for GithubKind {
    fn name(&self) -> &'static str {
        PROVIDER
    }

    fn split_remote(&self, remote: &str) -> Option<(String, String)> {
        split_remote(remote)
    }

    fn client(&self, engine: &Engine, token: &str) -> Arc<dyn Hub> {
        Arc::new(client(engine, token))
    }

    async fn login(&self, engine: &Engine) -> Result<Option<Arc<dyn HubLogin>>> {
        let Some(app) = engine.stored_app(PROVIDER, KIND_GITHUB_APP).await? else {
            return Ok(None);
        };
        if !can_sign(&app.private_key) {
            return Ok(None);
        }
        let api = engine.github_api.clone();
        Ok(Some(Arc::new(GithubApp { app, api })))
    }
}

/// The stored App, talking to one GitHub API base.
struct GithubApp {
    app: StoredApp,
    api: String,
}

#[async_trait]
impl HubLogin for GithubApp {
    async fn repositories(&self) -> Result<Vec<HubRepo>> {
        list_repositories(&http_client(), &self.job_grant()?).await
    }

    async fn token(&self, owner: &str, name: &str, to: TokenUse) -> Result<String> {
        let http = http_client();
        let jwt = self.job_grant()?;
        let scope = match to {
            TokenUse::Clone => TokenScope::clone(),
            TokenUse::Repository => TokenScope::repository(),
            TokenUse::Agent => return agent_token_at(&http, &self.api, &jwt, owner, name).await,
        };
        installation_token_at(&http, &self.api, &jwt, owner, name, &scope).await
    }

    fn job_grant(&self) -> Result<String> {
        mint_token(&self.app.app_id, &self.app.private_key)
    }

    fn bot_login(&self) -> Option<String> {
        self.app.slug.as_ref().map(|slug| format!("{slug}[bot]"))
    }

    async fn may_write_issues(&self, owner: &str, name: &str) -> Result<bool> {
        let jwt = self.job_grant()?;
        let grants = installation_grants_at(&http_client(), &self.api, &jwt, owner, name).await?;
        Ok(grants.is_some_and(|grants| {
            level_rank(grants["issues"].as_str().unwrap_or_default()) >= level_rank("write")
        }))
    }
}
