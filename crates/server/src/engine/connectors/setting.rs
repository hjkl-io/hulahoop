//! Storing a credential: the GitHub app, an agent's key, subscription file,
//! token and OAuth login, and the token a harness refreshed.

use crate::connectors;
use crate::connectors::{KIND_API_KEY, KIND_GITHUB_APP, KIND_SUBSCRIPTION};
use crate::decision::{Bar, Model, Source, DEFAULT_MODEL, ENTRY};
use crate::engine::*;
use crate::github::PROVIDER;
use crate::services::ConnectorService;
use hulahoop_core::credential;

impl Engine {
    /// Store (or replace) a GitHub app. The key is sealed before it reaches the
    /// database, and the app id with it: both identify the account the loop can
    /// act as, so neither belongs in a page a backup would copy in the clear.
    pub async fn set_github_app(&self, app_id: &str, private_key: &str) -> Result<Connection> {
        let app_id = app_id.trim();
        let private_key = private_key.trim();
        if app_id.is_empty() {
            bail!("a github app needs an app id; GitHub shows it next to the app name");
        }
        if private_key.is_empty() {
            bail!("a github app needs its private key; GitHub generates the .pem once");
        }
        let vault = self.vault()?;
        let payload = Self::sealed_payload(&[
            ("app_id", vault.seal_string(app_id)?),
            ("private_key", vault.seal_string(private_key)?),
        ]);
        ConnectorService::new(&self.db)
            .store(PROVIDER, KIND_GITHUB_APP, &payload, None)
            .await?;
        self.refresh_slug(app_id, private_key).await;
        self.connection("github").await
    }

    /// Store an API key for an agent CLI. The key is sealed like every other
    /// secret, and the adapter it belongs to decides where it goes.
    pub async fn set_agent_key(&self, id: &str, key: &str) -> Result<Connection> {
        let entry = connectors::entry(id)
            .ok_or_else(|| anyhow!("unknown connector `{id}`"))?
            .to_owned();
        let key = key.trim();
        if key.is_empty() {
            bail!(
                "a key is required; the CLI uses it as {} credentials",
                entry.provider
            );
        }
        if entry.kind != KIND_API_KEY {
            bail!("`{}` takes a login, not an API key", entry.name);
        }
        if entry.id == ENTRY {
            // One small question before anything is stored: a key that does
            // not work must not look connected. The model already chosen is
            // kept, so pasting a new key does not reset it.
            let chosen = ConnectorService::new(&self.db)
                .find(entry.provider, entry.kind)
                .await?
                .and_then(|row| row.plan);
            Model {
                source: Source::OpenRouter,
                base: self.decision_api.clone(),
                key: key.to_string(),
                model: chosen.unwrap_or_else(|| DEFAULT_MODEL.to_string()),
                timeout: self.decision_timeout,
                input_price: None,
                bar: Bar::DEFAULT,
            }
            .check()
            .await?;
        }
        let vault = self.vault()?;
        let payload = Self::sealed_payload(&[("secret", vault.seal_string(key)?)]);
        ConnectorService::new(&self.db)
            .store(entry.provider, entry.kind, &payload, Some("api key"))
            .await?;
        self.connection(entry.id).await
    }

    /// Store the credentials file a CLI wrote when it logged in. The contents are
    /// copied into every run's scratch home, so a subscription is used by a run and
    /// never by the host.
    pub async fn set_agent_subscription(&self, id: &str, contents: &str) -> Result<Connection> {
        let entry = connectors::entry(id)
            .ok_or_else(|| anyhow!("unknown connector `{id}`"))?
            .to_owned();
        let contents = contents.trim();
        if !contents.starts_with('{') {
            bail!("paste the contents of the credentials file, which is JSON starting with `{{`");
        }
        if entry.kind != KIND_SUBSCRIPTION {
            bail!("`{}` takes an API key, not a login", entry.name);
        }
        let Some(path) = connectors::credentials_file(entry.provider) else {
            bail!("`{}` does not take a credentials file", entry.name);
        };
        let vault = self.vault()?;
        let payload = Self::sealed_payload(&[("contents", vault.seal_string(contents)?)]);
        ConnectorService::new(&self.db)
            .store(entry.provider, entry.kind, &payload, Some(path))
            .await?;
        self.connection(entry.id).await
    }

    /// Store a token a login minted, for the CLIs that accept one in the
    /// environment. `claude setup-token` is the case this exists for: a token that
    /// lasts a year and rotates nothing, unlike the session file it replaces.
    pub async fn set_agent_token(&self, id: &str, token: &str) -> Result<Connection> {
        let entry = connectors::entry(id)
            .ok_or_else(|| anyhow!("unknown connector `{id}`"))?
            .to_owned();
        let token = token.trim();
        if token.len() < 20 {
            bail!("that does not look like a token; `claude setup-token` prints one line");
        }
        if entry.id != "claude-sub" {
            bail!("`{}` does not take a token", entry.name);
        }
        let vault = self.vault()?;
        let payload = Self::sealed_payload(&[("token", vault.seal_string(token)?)]);
        ConnectorService::new(&self.db)
            .store(entry.provider, entry.kind, &payload, Some("oauth token"))
            .await?;
        self.connection(entry.id).await
    }

    /// Seal the OAuth entry a sign-in produced. A new sign-in replaces the row's
    /// whole secret, a setup token or a pasted file included, so the newest login
    /// is the one runs use.
    pub(crate) async fn set_agent_oauth(
        &self,
        id: &str,
        oauth: &serde_json::Value,
        label: &str,
    ) -> Result<Connection> {
        let entry = connectors::entry(id).ok_or_else(|| anyhow!("unknown connector `{id}`"))?;
        if !credential::is_oauth(oauth) {
            bail!("the sign-in did not produce an OAuth login");
        }
        let vault = self.vault()?;
        let payload = Self::sealed_payload(&[("oauth", vault.seal_string(&oauth.to_string())?)]);
        ConnectorService::new(&self.db)
            .store(entry.provider, entry.kind, &payload, Some(label))
            .await?;
        self.connection(entry.id).await
    }

    /// Keep the token a harness refreshed during a run (or a central refresh
    /// produced). Only the row the run was given, only a login shaped like one
    /// (`{type: "oauth", access, refresh, expires, accountId?, email?,
    /// scopes?}`, other fields dropped) that expires in the future but within
    /// 30 days, and only one that expires later than the stored login: two runs
    /// that refreshed the same subscription race, and the newest token wins. The
    /// refreshed fields are laid over the stored entry, so an account id or an
    /// email the refresh did not repeat survives. `updated_at` stays: it is when
    /// the person connected, not when a token rotated. Returns whether the entry
    /// was stored.
    pub async fn store_refreshed_oauth(
        &self,
        connector: &str,
        row_id: Uuid,
        oauth: &serde_json::Value,
    ) -> Result<bool> {
        let entry = connectors::entry(connector)
            .ok_or_else(|| anyhow!("unknown connector `{connector}`"))?;
        let Some(refreshed) = connectors::checked_oauth(oauth, now_ms()) else {
            return Ok(false);
        };
        let Some(row) = ConnectorService::new(&self.db)
            .find(entry.provider, entry.kind)
            .await?
        else {
            return Ok(false);
        };
        if row.id != row_id {
            return Ok(false);
        }
        let vault = self.vault()?;
        let stored = Self::open_field(&vault, &row.secret_ciphertext, "oauth")
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
        let newer = match (
            stored.as_ref().and_then(credential::oauth_expires),
            refreshed
                .get("expires")
                .and_then(|expires| expires.as_f64()),
        ) {
            (Some(stored), Some(new)) => new > stored as f64,
            (Some(_), None) => false,
            (None, _) => true,
        };
        if !newer {
            return Ok(false);
        }
        let merged = connectors::merge_oauth(stored.as_ref(), refreshed);
        let mut payload: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&row.secret_ciphertext).unwrap_or_default();
        payload.insert(
            "oauth".into(),
            serde_json::Value::String(vault.seal_string(&merged.to_string())?),
        );
        // Compare-and-swap on the old payload, so a sign-in or another hand-back
        // that landed in between is never overwritten by this one.
        ConnectorService::new(&self.db)
            .replace_secret(
                row.id,
                &row.secret_ciphertext,
                &serde_json::Value::Object(payload).to_string(),
            )
            .await
    }
}
