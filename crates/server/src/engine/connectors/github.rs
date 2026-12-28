//! What comes from the stored GitHub app: its slug, the commit identity, the
//! tokens, and a repository's description as its host gives it.

use crate::connectors::KIND_GITHUB_APP;
use crate::engine::*;
use crate::github::{Github, TokenScope, PROVIDER};
use crate::services::{ConnectorService, RepoService};

impl Engine {
    /// Ask GitHub which app this key belongs to and remember the slug. Best
    /// effort: no network keeps the app, and the slug is learned on a later call.
    pub(super) async fn refresh_slug(&self, app_id: &str, private_key: &str) {
        if !github::can_sign(private_key) {
            return;
        }
        let Ok(jwt) = github::mint_token(app_id, private_key) else {
            return;
        };
        let Ok(http) = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
        else {
            return;
        };
        match github::fetch_slug(&http, &jwt).await {
            Ok(slug) => {
                if let Err(error) = ConnectorService::new(&self.db)
                    .set_label(PROVIDER, KIND_GITHUB_APP, &slug)
                    .await
                {
                    tracing::warn!(%error, "could not remember the app slug");
                }
            }
            Err(error) => {
                tracing::warn!(%error, "github did not name the app; the slug stays unknown");
            }
        }
    }

    pub async fn commit_identity(&self) -> Result<(Option<String>, Option<String>)> {
        let Some(app) = self.stored_app(PROVIDER, KIND_GITHUB_APP).await? else {
            return Ok((None, None));
        };
        if !github::can_sign(&app.private_key) {
            return Ok((None, None));
        }
        let slug = match app.slug.clone() {
            Some(slug) => Some(slug),
            // A stored app can predate the slug, and the slug is what makes the
            // commit address a GitHub bot instead of an unlinked string.
            None => {
                self.refresh_slug(&app.app_id, &app.private_key).await;
                self.stored_app(PROVIDER, KIND_GITHUB_APP)
                    .await?
                    .and_then(|app| app.slug)
            }
        };
        Ok((Some(app.app_id.clone()), slug))
    }

    /// An installation token limited to `repo` and to `scope`'s permissions, or
    /// `None` when the repository is not on GitHub, no usable app is stored, or
    /// GitHub would not mint it. Never the app's JWT, which reaches every
    /// installation.
    pub async fn repo_token(&self, repo: &Repo, scope: &TokenScope) -> Option<String> {
        let (owner, name) = github::split_remote(repo.remote_url.as_deref()?)?;
        let jwt = self.github_token().await.ok().flatten()?;
        github::installation_token_at(
            &github::http_client(),
            &self.github_api,
            &jwt,
            &owner,
            &name,
            scope,
        )
        .await
        .map_err(|error| tracing::warn!(%error, "no repository token for this run"))
        .ok()
    }

    /// The app's JWT, for job payloads and minting installation tokens. `None` when no app is stored or the
    /// stored key cannot sign, because handing out a token nobody can verify is
    /// worse than handing out nothing.
    pub async fn github_token(&self) -> Result<Option<String>> {
        let Some(app) = self.stored_app(PROVIDER, KIND_GITHUB_APP).await? else {
            return Ok(None);
        };
        if !github::can_sign(&app.private_key) {
            return Ok(None);
        }
        github::mint_token(&app.app_id, &app.private_key).map(Some)
    }

    /// The token an agent's `gh` uses: an installation token for the run's
    /// repository, read-only. Never the app's JWT. `None` when the run has no
    /// repository, no GitHub remote, no usable app, or GitHub refuses the mint;
    /// the agent then has no token and the run goes on.
    pub async fn agent_github_token(&self, repo: Option<&Repo>) -> Option<String> {
        let (owner, name) = github::split_remote(repo?.remote_url.as_deref()?)?;
        let jwt = self.github_token().await.ok().flatten()?;
        match github::agent_token_at(
            &github::http_client(),
            &self.github_api,
            &jwt,
            &owner,
            &name,
        )
        .await
        {
            Ok(token) => Some(token),
            Err(error) => {
                tracing::warn!("no GitHub token for the agent on {owner}/{name}: {error:#}");
                None
            }
        }
    }

    /// Give a never-described repository its first description: GitHub's, else
    /// its README's first line. A description already set, even an empty one a
    /// person chose, is kept. When GitHub could not be asked or the base has no
    /// files, and there is nothing to seed, the column stays unset so a later
    /// fetch tries again.
    pub(in crate::engine) async fn seed_description(
        &self,
        repo_id: Uuid,
        readme: Option<&str>,
    ) -> Result<()> {
        let repos = RepoService::new(&self.db);
        let repo = repos
            .find(repo_id)
            .await?
            .filter(|repo| repo.description.is_none());
        let Some(repo) = repo else {
            return Ok(());
        };
        let host = self.host_description(&repo).await;
        let seed = description_seed(host.as_ref().ok().and_then(Option::as_deref), readme);
        // An empty repository's README is still to come; an empty seed would
        // keep it from ever being read.
        if seed.is_empty() && (host.is_err() || repo.base_empty) {
            return Ok(());
        }
        repos.seed_description(repo_id, &seed).await
    }

    /// The repository's description on GitHub: `Ok(None)` when it is not on
    /// GitHub or no token can be had, an error when GitHub could not be read.
    async fn host_description(&self, repo: &Repo) -> Result<Option<String>> {
        let Some((owner, name)) = repo.remote_url.as_deref().and_then(github::split_remote) else {
            return Ok(None);
        };
        let Some(token) = self.agent_github_token(Some(repo)).await else {
            return Ok(None);
        };
        let body = Github::new(&self.github_api, &token)
            .repo(&owner, &name)
            .await?;
        Ok(body["description"].as_str().map(str::to_string))
    }
}
