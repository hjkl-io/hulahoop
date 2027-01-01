//! A `hub_issue_syncs` row as the server uses it.

use hulahoop_entity::hub_issue_syncs::Model;
use uuid::Uuid;

/// How far the poll of a repository's hub issues has come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubIssueSync {
    pub repo_id: Uuid,
    /// When the sync was first turned on.
    pub started_at: String,
    /// The newest change to an issue already read, in the hub's time.
    pub issues_seen_until: Option<String>,
    /// The newest change to a comment already read, in the hub's time.
    pub comments_seen_until: Option<String>,
    /// What stops the sync; none while it works.
    pub problem: Option<String>,
    /// When a poll last moved a cursor.
    pub synced_at: Option<String>,
}

impl From<Model> for HubIssueSync {
    fn from(row: Model) -> Self {
        Self {
            repo_id: row.repo_id,
            started_at: row.started_at,
            issues_seen_until: row.issues_seen_until,
            comments_seen_until: row.comments_seen_until,
            problem: row.problem,
            synced_at: row.synced_at,
        }
    }
}
