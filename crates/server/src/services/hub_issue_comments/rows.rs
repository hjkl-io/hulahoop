//! A `hub_issue_comments` row as the server uses it.

use crate::services::hub_issues::BY_HULAHOOP;
use hulahoop_entity::hub_issue_comments::Model;
use uuid::Uuid;

/// Which comment on the repository's hub a task's comment is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubCommentMap {
    pub comment_id: Uuid,
    pub issue_id: Uuid,
    pub repo_id: Uuid,
    /// The hub's id of the comment, such as `github-812`.
    pub hub_ref: String,
    /// The side that wrote it: `hub` or `hulahoop`.
    pub created_by: String,
    pub author_login: String,
    /// Its author is not one of the repository's own people.
    pub outside: bool,
    pub created_at: String,
}

impl HubCommentMap {
    /// The login of whoever wrote it, when they are not one of the repository's
    /// own people.
    pub fn from_outside(&self) -> Option<&str> {
        self.outside.then_some(self.author_login.as_str())
    }

    /// Hulahoop wrote it on the hub: it was posted from the task.
    pub fn posted(&self) -> bool {
        self.created_by == BY_HULAHOOP
    }
}

impl From<Model> for HubCommentMap {
    fn from(row: Model) -> Self {
        Self {
            comment_id: row.comment_id,
            issue_id: row.issue_id,
            repo_id: row.repo_id,
            hub_ref: row.hub_ref,
            created_by: row.created_by,
            author_login: row.author_login,
            outside: row.outside != 0,
            created_at: row.created_at,
        }
    }
}
