//! A `hub_milestones` row as the server uses it.

use hulahoop_entity::hub_milestones::Model;
use uuid::Uuid;

/// Which milestone on a repository's hub a milestone is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubMilestoneLink {
    pub milestone_id: Uuid,
    pub repo_id: Uuid,
    pub number: i64,
    pub url: String,
    /// The name as last sent to the hub.
    pub title: String,
    pub created_at: String,
}

impl From<Model> for HubMilestoneLink {
    fn from(row: Model) -> Self {
        Self {
            milestone_id: row.milestone_id,
            repo_id: row.repo_id,
            number: row.number,
            url: row.url,
            title: row.title,
            created_at: row.created_at,
        }
    }
}
