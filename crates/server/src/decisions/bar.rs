//! Setting how sure the decision model must be, on the connection that
//! serves it.

use super::{provider_of, DecisionSetup};
use crate::auth;
use crate::connectors::KIND_API_KEY;
use crate::decision::Bar;
use crate::engine::Engine;
use crate::services::ConnectorService;
use anyhow::{bail, Result};
use uuid::Uuid;

impl Engine {
    /// Set how sure the decision model must be, on the chosen source's
    /// connection. For an owner; refused outside [`Bar`]'s range and when
    /// that source is not connected. The next reading is held to it.
    pub async fn set_decision_bar(&self, by: Uuid, bar: f64) -> Result<DecisionSetup> {
        let workspace = auth::primary_workspace(&self.db).await?;
        if let Err(refused) = auth::require_owner(&self.db, by, workspace).await {
            bail!("{}", auth::describe(&refused));
        }
        let bar = Bar::new(bar)?;
        let provider = provider_of(self.decision_source().await?);
        let stored = ConnectorService::new(&self.db)
            .set_decision_bar(provider, KIND_API_KEY, bar.value())
            .await?;
        if !stored {
            bail!("connect a decision model before setting how sure it must be");
        }
        self.decision_setup().await
    }
}
