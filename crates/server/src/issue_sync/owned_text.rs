//! Whose the title and the description of a linked task are.

use crate::engine::Engine;
use crate::services::hub_issues::BY_HUB;
use crate::services::{HubIssueService, IssueService};
use anyhow::{bail, Result};
use uuid::Uuid;

impl Engine {
    /// Fails when the task's title and description belong to the hub issue
    /// that created it. For edits by a person or Lumi; a checklist tick is
    /// Hulahoop's own and does not ask.
    pub async fn refuse_hub_owned_text(&self, issue_id: Uuid) -> Result<()> {
        let link = HubIssueService::new(&self.db).of_issue(issue_id).await?;
        let Some(link) = link.filter(|link| link.created_by == BY_HUB) else {
            return Ok(());
        };
        let key = IssueService::new(&self.db).get(issue_id).await?.issue_key;
        bail!(
            "`{key}`'s title and description come from GitHub issue #{}. Edit them there.",
            link.number
        );
    }
}
