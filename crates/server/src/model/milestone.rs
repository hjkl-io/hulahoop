//! A milestone's row.

use async_graphql::SimpleObject;
use chrono::{DateTime, Utc};
use uuid::Uuid;

/// A goal that groups a workspace's or a project's tasks.
#[derive(Debug, Clone, serde::Serialize, SimpleObject)]
// `complex` lets `gql/hub_milestones.rs` add where it is on a hub.
#[graphql(complex)]
pub struct Milestone {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub project_id: Option<Uuid>,
    pub title: String,
    pub body: String,
    pub status: String,
    pub target_date: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
