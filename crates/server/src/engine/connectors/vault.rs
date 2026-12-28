//! Sealed fields: the vault, one field out of a stored payload, and a stored
//! row's secrets opened.

use crate::connectors::Entry;
use crate::engine::*;
use crate::services::ConnectorService;
use crate::vault::Vault;

impl Engine {
    pub(crate) fn vault(&self) -> Result<Vault> {
        Vault::open(&self.db.data_dir)
    }

    /// One field out of the stored payload. Each field is sealed on its own, so
    /// reading the app id never requires opening the private key.
    pub(crate) fn open_field(vault: &Vault, payload: &str, field: &str) -> Option<String> {
        let sealed = Self::payload_field(payload, field)?;
        vault.open_string(&sealed).ok()
    }

    /// One sealed field out of a stored payload. Payloads written before the envelope
    /// was JSON look like `{"app_id":v1:…,"private_key":v1:…}`, with the ciphertexts
    /// unquoted; a GitHub app stored then is still worth reading, and asking the user
    /// to paste a working key again because of a formatting change is a bad trade.
    pub(super) fn payload_field(payload: &str, field: &str) -> Option<String> {
        if let Ok(map) = serde_json::from_str::<serde_json::Value>(payload) {
            return map.get(field)?.as_str().map(str::to_string);
        }
        let head = format!("\"{field}\":");
        let start = payload.find(&head)? + head.len();
        let rest = &payload[start..];
        let end = rest.find([',', '}']).unwrap_or(rest.len());
        let value = rest[..end].trim().trim_matches('"');
        if value.is_empty() {
            return None;
        }
        Some(value.to_string())
    }

    pub(in crate::engine) fn sealed_payload(fields: &[(&str, String)]) -> String {
        let mut map = serde_json::Map::new();
        for (name, value) in fields {
            map.insert(
                (*name).to_string(),
                serde_json::Value::String(value.clone()),
            );
        }
        serde_json::Value::Object(map).to_string()
    }

    /// The stored app's credentials, or `None` when nothing is stored or the
    /// vault cannot open what is stored. An unreadable credential is a reason to
    /// refuse work, not a reason to guess.
    pub(crate) async fn stored_app(&self, provider: &str, kind: &str) -> Result<Option<StoredApp>> {
        let Some(row) = ConnectorService::new(&self.db).find(provider, kind).await? else {
            return Ok(None);
        };
        let vault = self.vault()?;
        let (Some(app_id), Some(private_key)) = (
            Self::open_field(&vault, &row.secret_ciphertext, "app_id"),
            Self::open_field(&vault, &row.secret_ciphertext, "private_key"),
        ) else {
            return Ok(None);
        };
        Ok(Some(StoredApp {
            app_id,
            private_key,
            slug: row.label,
            updated_at: row.updated_at,
        }))
    }

    /// Every secret field of one entry's row, opened. `None` when the entry has
    /// no row.
    pub(crate) async fn secrets(&self, entry: &Entry) -> Result<Option<Secrets>> {
        let Some(row) = ConnectorService::new(&self.db)
            .find(entry.provider, entry.kind)
            .await?
        else {
            return Ok(None);
        };
        let vault = self.vault()?;
        let open = |field| Self::open_field(&vault, &row.secret_ciphertext, field);
        Ok(Some(Secrets {
            row: row.id,
            version: row.login_version,
            secret: open("secret"),
            token: open("token"),
            contents: open("contents"),
            oauth: open("oauth"),
        }))
    }
}
