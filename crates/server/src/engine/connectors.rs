//! Connectors and credentials: what is stored, which login a run is given, the
//! GitHub tokens and commit identity that come from them, and a repository's
//! description as its host gives it.

use super::*;
use crate::connectors;
use crate::connectors::{Entry, ENTRIES};
use crate::services::{ConnectorService, CostService, WorkspaceService};
use sea_orm::TransactionTrait;

mod connections;
mod credentials;
mod github;
mod setting;
mod vault;

impl Engine {
    /// Every provider the screen offers, stored or not. "Available" and
    /// "connected" are two different answers, and only a complete list shows both.
    pub const ENTRIES: [Entry; 6] = ENTRIES;

    /// Say which plan a connected entry is on. A plan with a published fee fills
    /// in Cost control's plan for every workspace, keeping any allowance already
    /// set there; a plan without one, or clearing the plan, leaves Cost control
    /// alone.
    pub async fn set_connector_plan(&self, id: &str, plan: Option<&str>) -> Result<Connection> {
        let entry = connectors::entry(id).ok_or_else(|| anyhow!("unknown connector `{id}`"))?;
        let plan = match plan.map(str::trim).filter(|plan| !plan.is_empty()) {
            Some(plan) => Some(
                connectors::plans(entry.id)
                    .iter()
                    .find(|known| known.id == plan)
                    .ok_or_else(|| anyhow!("`{}` has no plan `{plan}`", entry.name))?,
            ),
            None => None,
        };
        // The plan and Cost control's copy of it change together or not at all.
        let transaction = self.db.orm.begin().await?;
        let updated = ConnectorService::set_plan_in(
            &transaction,
            entry.provider,
            entry.kind,
            plan.map(|plan| plan.id),
        )
        .await?;
        if !updated {
            bail!("connect {} before choosing its plan", entry.name);
        }
        if let Some((plan, fee)) = plan.and_then(|plan| plan.fee.map(|fee| (plan, fee))) {
            let label = format!("{} · {}", entry.name, plan.name);
            let workspaces = WorkspaceService::ids_in(&transaction).await?;
            for workspace in workspaces {
                CostService::save_plan_fee_in(&transaction, workspace, entry.id, &label, fee)
                    .await?;
            }
        }
        transaction.commit().await?;
        self.connection(entry.id).await
    }
}
