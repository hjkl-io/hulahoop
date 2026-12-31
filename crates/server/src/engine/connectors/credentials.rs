//! A run's credential: which stored login an adapter is given, and, for a
//! sign-in only Pi uses, its renewal before the run starts.

use crate::connectors;
use crate::connectors::Entry;
use crate::engine::*;
use crate::signin;
use hulahoop_core::credential;
use hulahoop_core::credential::PI_AUTH_FILE;
use std::fs;
use std::fs::{DirBuilder, OpenOptions};
use std::process::Stdio;
use tokio::process::Command;
use tokio::time;

impl Engine {
    /// What a run of this adapter authenticates with: a key in the environment, or
    /// a login file. `connector` is the entry the agent chose, which matters where
    /// a harness offers more than one; an empty one takes whatever is connected,
    /// subscription first. A Pi run also needs its `model`, because the model's
    /// provider decides which entry can serve it.
    pub async fn agent_credential(
        &self,
        adapter: hulahoop_core::Adapter,
        connector: Option<&str>,
        model: Option<&str>,
    ) -> Result<Credential> {
        let chosen = connector
            .filter(|id| !id.is_empty())
            .and_then(connectors::entry)
            .filter(|entry| {
                connectors::for_adapter(adapter)
                    .iter()
                    .any(|offered| offered.id == entry.id)
            });
        match adapter {
            hulahoop_core::Adapter::Pi => self.pi_credential(chosen, model).await,
            _ => self.claude_code_credential(adapter, chosen).await,
        }
    }

    /// Claude Code takes the chosen entry or, with none, the first connected one.
    async fn claude_code_credential(
        &self,
        adapter: hulahoop_core::Adapter,
        chosen: Option<&'static Entry>,
    ) -> Result<Credential> {
        let candidates = match chosen {
            Some(entry) => vec![entry],
            None => connectors::for_adapter(adapter),
        };
        for entry in candidates {
            let Some(secrets) = self.fresh_secrets(entry).await? else {
                continue;
            };
            let credential = connectors::claude_code_credential(entry, &secrets);
            if !credential.is_empty() {
                return Ok(credential);
            }
        }
        Ok(Credential::default())
    }

    /// Pi's precedence: the agent's choice when it serves the model's provider,
    /// then that provider's own entries. A choice that cannot serve the model
    /// (a Claude key for an OpenCode model) is ignored rather than failing the
    /// run, and so is a chosen entry that is not connected: the provider's other
    /// entries are the next best answer. With none of them connected the run
    /// cannot start, and the error names the connector to add.
    async fn pi_credential(
        &self,
        chosen: Option<&'static Entry>,
        model: Option<&str>,
    ) -> Result<Credential> {
        let provider = model.and_then(connectors::pi_provider_of);
        let mut candidates: Vec<&'static Entry> = chosen
            .filter(|entry| entry.pi_provider.is_some() && entry.pi_provider == provider)
            .into_iter()
            .collect();
        if let Some(provider) = provider {
            candidates.extend(connectors::for_pi_provider(provider));
        }
        for entry in candidates {
            let Some(secrets) = self.fresh_secrets(entry).await? else {
                continue;
            };
            let credential = connectors::pi_credential(entry, &secrets);
            if !credential.is_empty() {
                return Ok(credential);
            }
        }
        Err(MissingProviderKey {
            model: model.unwrap_or_default().to_string(),
        }
        .into())
    }

    /// A row's secrets. Only an entry with `renewed_at_claim` has a login about
    /// to expire renewed here first; every other sign-in is handed over as
    /// stored, and its harness renews it inside the run.
    ///
    /// Pi refreshes an expired token itself, and providers rotate the refresh
    /// token on every use, so two Pi runs (or the Lumi lane beside a run)
    /// refreshing the same login would spend one refresh token twice and lose
    /// the login. Renewing here, one claim at a time per row, hands every run a
    /// token with at least half an hour left. A renewal that fails leaves the
    /// run on the stored login.
    async fn fresh_secrets(&self, entry: &'static Entry) -> Result<Option<Secrets>> {
        let Some(secrets) = self.secrets(entry).await? else {
            return Ok(None);
        };
        if !entry.renewed_at_claim {
            return Ok(Some(secrets));
        }
        let Some(key) = entry.pi_provider else {
            return Ok(Some(secrets));
        };
        if secrets.refreshing_entry().is_none() {
            return Ok(Some(secrets));
        }
        let lock = {
            let mut locks = self
                .refresh_locks
                .lock()
                .map_err(|_| anyhow!("refresh locks poisoned"))?;
            locks.entry(secrets.row).or_default().clone()
        };
        let _turn = lock.lock().await;
        // Another claim may have refreshed this login while this one waited.
        let Some(secrets) = self.secrets(entry).await? else {
            return Ok(None);
        };
        let Some(login) = secrets.refreshing_entry() else {
            return Ok(Some(secrets));
        };
        let expires = credential::oauth_expires(&login);
        if expires.is_some_and(|expires| expires > now_ms() + REFRESH_AHEAD_MS) {
            return Ok(Some(secrets));
        }
        match self.refresh_centrally(entry, key, &secrets, &login).await {
            Ok(true) => self.secrets(entry).await,
            Ok(false) => Ok(Some(secrets)),
            Err(error) => {
                // The error names a step, never the login: nothing from Pi's
                // output or the file is put in it.
                tracing::warn!(connector = entry.id, %error, "could not refresh a login before a run; the run gets the stored one");
                Ok(Some(secrets))
            }
        }
    }

    /// Refresh one login with `pi auth print-bearer-token`, in a private home
    /// holding only that login, and store what Pi wrote back. The token Pi
    /// prints is discarded unread. Whether a newer login was stored.
    async fn refresh_centrally(
        &self,
        entry: &'static Entry,
        key: &str,
        secrets: &Secrets,
        login: &serde_json::Value,
    ) -> Result<bool> {
        let home = signin::private_home(&self.db.data_dir, "refresh")?;
        let refreshed = self.run_refresh(&home, key, login).await;
        let _ = fs::remove_dir_all(&home);
        let refreshed = refreshed?;
        if refreshed == *login {
            return Ok(false);
        }
        self.store_refreshed_oauth(entry.id, secrets.row, &refreshed)
            .await
    }

    async fn run_refresh(
        &self,
        home: &path::Path,
        key: &str,
        login: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        use std::io::Write;
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let auth = home.join(PI_AUTH_FILE);
        let directory = auth.parent().ok_or_else(|| anyhow!("no login directory"))?;
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&auth)?
            .write_all(serde_json::json!({ key: login }).to_string().as_bytes())?;
        let mut command = Command::new(&self.pi_bin);
        command
            .args([
                "auth",
                "print-bearer-token",
                "--provider",
                key,
                "--min-expiry",
                "30m",
            ])
            .env_clear()
            .env("HOME", home)
            .env("PATH", env::var_os("PATH").unwrap_or_default())
            .env("NO_COLOR", "1")
            .envs(signin::pass_through_env())
            .current_dir(home)
            .stdin(Stdio::null())
            // The bearer token itself: never read, never logged.
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let status = time::timeout(REFRESH_TIMEOUT, command.status())
            .await
            .map_err(|_| anyhow!("pi did not refresh within {REFRESH_TIMEOUT:?}"))?
            .map_err(|error| anyhow!("could not start pi: {}", error.kind()))?;
        if !status.success() {
            bail!("pi exited with {status}");
        }
        let written = fs::read(&auth)?;
        if written.len() > 64 * 1024 {
            bail!("pi wrote an oversized login file");
        }
        let written: serde_json::Value = serde_json::from_slice(&written)
            .map_err(|_| anyhow!("pi wrote an unreadable login file"))?;
        written
            .get(key)
            .cloned()
            .ok_or_else(|| anyhow!("pi's login file lost the provider"))
    }
}
