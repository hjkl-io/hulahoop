//! Connections as the screen sees them: the list, one entry, the Pi providers
//! a connected entry serves, and forgetting a stored credential.

use crate::connectors;
use crate::connectors::{Entry, ENTRIES};
use crate::engine::*;
use crate::services::ConnectorService;
use crate::vault::Vault;

impl Engine {
    /// Whether a stored secret can still act is the only honest definition of
    /// "connected": an app whose key cannot sign is not the app it claims to be,
    /// and a key the CLI would reject is not a login.
    pub async fn connections(&self) -> Result<Vec<Connection>> {
        let mut connections = Vec::with_capacity(Self::ENTRIES.len());
        let vault = self.vault()?;
        for entry in &ENTRIES {
            let row = ConnectorService::new(&self.db)
                .find(entry.provider, entry.kind)
                .await?;
            connections.push(Self::connection_of(entry, row.as_ref(), &vault));
        }
        Ok(connections)
    }

    fn connection_of(entry: &Entry, row: Option<&ConnectorRow>, vault: &Vault) -> Connection {
        let (connected, app_id) = match row {
            None => (false, None),
            Some(row) => {
                let open = |field| Self::open_field(vault, &row.secret_ciphertext, field);
                let app_id = open("app_id");
                let private_key = open("private_key");
                // Sealed and openable is what every entry can prove locally;
                // a github app has one more answer, whether the key parses.
                let openable = app_id.is_some()
                    || private_key.is_some()
                    || ["secret", "token", "contents", "oauth"]
                        .into_iter()
                        .any(|field| open(field).is_some());
                let signs = private_key.as_deref().is_none_or(github::can_sign);
                (openable && signs, if openable { app_id } else { None })
            }
        };
        Connection {
            id: entry.id.to_string(),
            provider: entry.provider.to_string(),
            kind: entry.kind.to_string(),
            group: entry.group.to_string(),
            name: entry.name.to_string(),
            icon: entry.icon.to_string(),
            desc: entry.desc.to_string(),
            enables: entry.enables.to_string(),
            connected,
            app_id,
            label: row.and_then(|row| row.label.clone()),
            connected_at: row.map(|row| row.updated_at),
            plans: connectors::plans(entry.id)
                .iter()
                .map(|plan| ConnectorPlan {
                    id: plan.id.to_string(),
                    name: plan.name.to_string(),
                })
                .collect(),
            plan: row.and_then(|row| row.plan.clone()),
            harnesses: connectors::harnesses(entry.id)
                .into_iter()
                .map(str::to_string)
                .collect(),
        }
    }

    /// The Pi providers a connected entry serves, for the model list. A row
    /// holding a secret field counts; nothing is opened, so the model list
    /// costs one query rather than a decryption per field.
    pub async fn connected_pi_providers(&self) -> Result<Vec<&'static str>> {
        let rows = ConnectorService::new(&self.db).list().await?;
        let mut providers = Vec::new();
        for ConnectorRow {
            provider,
            kind,
            secret_ciphertext: payload,
            ..
        } in rows
        {
            let Some(pi_provider) =
                connectors::find(&provider, &kind).and_then(|entry| entry.pi_provider)
            else {
                continue;
            };
            let holds_secret = ["secret", "token", "contents", "oauth"]
                .into_iter()
                .any(|field| Self::payload_field(&payload, field).is_some());
            if holds_secret && !providers.contains(&pi_provider) {
                providers.push(pi_provider);
            }
        }
        // The entries' order, so the list does not depend on row order.
        providers.sort_by_key(|provider| {
            ENTRIES
                .iter()
                .position(|entry| entry.pi_provider == Some(*provider))
        });
        Ok(providers)
    }

    /// Forget a stored credential. The loop stops acting as that provider, so the
    /// next attempt goes back to what the machine has until one is stored again.
    /// The plan goes with the row.
    pub async fn clear_connection(&self, id: &str) -> Result<Connection> {
        let entry = connectors::entry(id).ok_or_else(|| anyhow!("unknown connector `{id}`"))?;
        ConnectorService::new(&self.db)
            .delete(entry.provider, entry.kind)
            .await?;
        Ok(Self::connection_of(entry, None, &self.vault()?))
    }

    /// One entry as the screen sees it.
    pub async fn connection(&self, id: &str) -> Result<Connection> {
        let all = self.connections().await?;
        all.into_iter()
            .find(|connection| connection.id == id)
            .ok_or_else(|| anyhow!("unknown connector `{id}`"))
    }
}
