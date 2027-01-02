//! A `hub_issues` row as the server uses it.

use super::BY_HUB;
use hulahoop_entity::hub_issues::Model;
use uuid::Uuid;

/// Which issue on the repository's hub a task is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubIssueLink {
    pub issue_id: Uuid,
    pub repo_id: Uuid,
    pub number: i64,
    pub url: String,
    /// The side that created it: `hub` or `hulahoop`.
    pub created_by: String,
    pub author_login: String,
    /// Its author is not one of the repository's own people.
    pub outside: bool,
    pub accepted_at: Option<String>,
    pub accepted_by: Option<Uuid>,
    /// `open` or `closed`, as last seen.
    pub state: String,
    /// SHA-256 hex of the title, a newline and the description as imported.
    /// For an issue Hulahoop created: of the title and the issue text as last
    /// sent.
    pub text_seen: String,
    pub hub_updated_at: Option<String>,
    /// The hub milestone Hulahoop last attached.
    pub milestone_number: Option<i64>,
    /// When the close of its finished task was sent, or found done on the hub.
    /// `None` for an unfinished task and for a close still to send.
    pub close_sent_at: Option<String>,
    pub created_at: String,
}

impl HubIssueLink {
    /// From outside, and no person has accepted it yet.
    pub fn awaiting_acceptance(&self) -> bool {
        self.outside && self.accepted_at.is_none()
    }

    /// The login of whoever filed it, when the hub made the task and its author
    /// is not one of the repository's own people. Acceptance does not change it.
    pub fn from_outside(&self) -> Option<&str> {
        (self.created_by == BY_HUB && self.outside).then_some(self.author_login.as_str())
    }
}

impl From<Model> for HubIssueLink {
    fn from(row: Model) -> Self {
        Self {
            issue_id: row.issue_id,
            repo_id: row.repo_id,
            number: row.number,
            url: row.url,
            created_by: row.created_by,
            author_login: row.author_login,
            outside: row.outside != 0,
            accepted_at: row.accepted_at,
            accepted_by: row.accepted_by,
            state: row.state,
            text_seen: row.text_seen,
            hub_updated_at: row.hub_updated_at,
            milestone_number: row.milestone_number,
            close_sent_at: row.close_sent_at,
            created_at: row.created_at,
        }
    }
}
