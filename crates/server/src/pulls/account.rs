//! The person's GitHub token, and which client reads a repository: theirs or the App's.

use super::{token_hint, GithubAccount, LinkedRepo, PROVIDER, TOKEN_PROBES_AT_ONCE};
use crate::engine::Engine;
use crate::hub::{Hub, HubError, TokenUse};
use crate::services::personal_tokens::{NewPersonalToken, PersonalToken};
use crate::services::{PersonalTokenService, PullRequestService};
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use futures::stream;
use std::future::Future;
use std::sync::Arc;

impl Engine {
    /// The person's GitHub account, if they gave a token.
    pub async fn github_account(&self) -> Result<Option<GithubAccount>> {
        Ok(self.token_row(PROVIDER).await?.map(|row| GithubAccount {
            login: row.login,
            name: row.name,
            avatar_url: row.avatar_url,
            token_hint: row.token_hint,
            validated_at: row.validated_at,
            problems: serde_json::from_str(&row.problems).unwrap_or_default(),
        }))
    }

    /// Checks a token with GitHub, then keeps it sealed. GitHub has to say who
    /// it belongs to, or nothing is stored; what it cannot do in the linked
    /// repositories is stored beside it as plain sentences.
    pub async fn set_github_token(&self, token: &str) -> Result<GithubAccount> {
        let token = token.trim();
        if token.is_empty() {
            bail!("the token is empty");
        }
        let hub = self.hubs.get(PROVIDER)?.client(self, token);
        let user = hub
            .account()
            .await
            .map_err(|error| anyhow!("GitHub did not accept this token. {error}"))?;
        let login = Some(user.login)
            .filter(|login| !login.is_empty())
            .ok_or_else(|| anyhow!("GitHub accepted the token but named no account"))?;

        // A few repositories at a time: one slow repository should not hold the
        // Save button for the length of every other one's probes.
        use futures::StreamExt;
        let probes = stream::iter(self.linked_repos().await?)
            .map(|repo| {
                let hub = Arc::clone(&hub);
                async move {
                    let full = repo.full_name();
                    let mut problems = Vec::new();
                    match hub.repo_info(&repo.owner, &repo.name).await {
                        Err(_) => {
                            problems.push(format!("cannot see {full}"));
                            return problems;
                        }
                        Ok(seen) => {
                            if seen.can_push == Some(false) {
                                problems.push(format!("cannot merge pull requests in {full}"));
                            }
                        }
                    }
                    if hub.can_list_pulls(&repo.owner, &repo.name).await.is_err() {
                        problems.push(format!("cannot read pull requests in {full}"));
                    }
                    problems
                }
            })
            .buffered(TOKEN_PROBES_AT_ONCE)
            .collect::<Vec<_>>()
            .await;
        let problems: Vec<String> = probes.into_iter().flatten().collect();

        let account = GithubAccount {
            login,
            name: user.name,
            avatar_url: user.avatar_url,
            token_hint: token_hint(token),
            validated_at: Utc::now(),
            problems,
        };
        let sealed = self.vault()?.seal_string(token)?;
        let user_id = self.db.local_user_id().await?;
        let problems = serde_json::to_string(&account.problems)?;
        PersonalTokenService::new(&self.db)
            .store(
                user_id,
                PROVIDER,
                NewPersonalToken {
                    secret_ciphertext: &sealed,
                    login: &account.login,
                    name: account.name.as_deref(),
                    avatar_url: account.avatar_url.as_deref(),
                    token_hint: &account.token_hint,
                    problems: &problems,
                    validated_at: &account.validated_at.to_rfc3339(),
                },
            )
            .await?;
        // Pending comments keep the name they were written under; with a token
        // they are the person's, not an anonymous "you".
        PullRequestService::new(&self.db)
            .name_comments(&account.login)
            .await?;
        tracing::info!(login = %account.login, "github token stored");
        Ok(account)
    }

    /// Forgets the person's token. Returns whether there was one.
    pub async fn clear_github_token(&self) -> Result<bool> {
        let user_id = self.db.local_user_id().await?;
        PersonalTokenService::new(&self.db)
            .delete(user_id, PROVIDER)
            .await
    }

    /// The person's token as stored for the kind of hub called `hub`.
    pub(super) async fn token_row(&self, hub: &str) -> Result<Option<PersonalToken>> {
        let user_id = self.db.local_user_id().await?;
        PersonalTokenService::new(&self.db).find(user_id, hub).await
    }

    /// The person's token for the kind of hub called `hub`, opened from the
    /// vault, and the login it belongs to.
    pub(crate) async fn personal_token(&self, hub: &str) -> Result<Option<(String, String)>> {
        let Some(row) = self.token_row(hub).await? else {
            return Ok(None);
        };
        let token = self.vault()?.open_string(&row.secret_ciphertext)?;
        Ok(Some((token, row.login)))
    }

    /// The token of Hulahoop's own login for one repository, or none when its
    /// hub has no login stored. Tokens are kept for most of their hour.
    pub(crate) async fn app_token(&self, repo: &LinkedRepo) -> Result<Option<String>> {
        let (hub, owner, name) = (&repo.hub, &repo.owner, &repo.name);
        if let Some(token) = self.github_cache.app_token(hub, owner, name) {
            return Ok(Some(token));
        }
        let Some(login) = self.hubs.get(hub)?.login(self).await? else {
            return Ok(None);
        };
        let token = login.token(owner, name, TokenUse::Repository).await?;
        self.github_cache.keep_app_token(hub, owner, name, &token);
        Ok(Some(token))
    }

    /// The hub `repo` is on, as `token` sees it.
    pub(crate) fn hub(&self, repo: &LinkedRepo, token: &str) -> Result<Arc<dyn Hub>> {
        Ok(self.hubs.get(&repo.hub)?.client(self, token))
    }

    /// The repository's hub as the person, and their login there.
    pub(super) async fn personal_hub(
        &self,
        repo: &LinkedRepo,
    ) -> Result<Option<(Arc<dyn Hub>, String)>> {
        let Some((token, login)) = self.personal_token(&repo.hub).await? else {
            return Ok(None);
        };
        Ok(Some((self.hub(repo, &token)?, login)))
    }

    /// The repository's hub as Hulahoop's own login, or none when it has none.
    pub(super) async fn app_hub(&self, repo: &LinkedRepo) -> Result<Option<Arc<dyn Hub>>> {
        let Some(token) = self.app_token(repo).await? else {
            return Ok(None);
        };
        Ok(Some(self.hub(repo, &token)?))
    }

    /// The login Hulahoop's own pull requests are authored by on the kind of
    /// hub called `hub`, when it is known.
    pub(super) async fn app_bot_login(&self, hub: &str) -> Option<String> {
        let kind = self.hubs.get(hub).ok()?;
        kind.login(self).await.ok()??.bot_login()
    }

    /// [`Self::read_as`] with the client of the repository's own hub.
    pub(crate) async fn read_hub<T, F, Fut>(&self, repo: &LinkedRepo, read: F) -> Result<T>
    where
        F: Fn(Arc<dyn Hub>) -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        let kind = self.hubs.get(&repo.hub)?;
        self.read_as(repo, |token| kind.client(self, token), read)
            .await
    }

    /// Runs `read` with the person's token, falling back to the App when there
    /// is no token or GitHub would not show the repository to it. `client`
    /// makes what `read` is handed from the token.
    pub(crate) async fn read_as<C, T, M, F, Fut>(
        &self,
        repo: &LinkedRepo,
        client: M,
        read: F,
    ) -> Result<T>
    where
        M: Fn(&str) -> C,
        F: Fn(C) -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        let full = repo.full_name();
        if let Some((token, _)) = self.personal_token(&repo.hub).await? {
            match read(client(&token)).await {
                Ok(value) => return Ok(value),
                Err(error) if HubError::is_denied(&error) => {
                    tracing::debug!(repo = %full, "the token cannot read this repository: {error:#}");
                    match self.app_token(repo).await {
                        Ok(Some(app)) => return read(client(&app)).await,
                        _ => return Err(error),
                    }
                }
                Err(error) => return Err(error),
            }
        }
        match self.app_token(repo).await {
            Ok(Some(app)) => read(client(&app)).await,
            Ok(None) => bail!("no GitHub access for {full}"),
            Err(error) => bail!("no GitHub access for {full}: {error:#}"),
        }
    }
}
