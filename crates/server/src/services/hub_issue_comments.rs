//! Which comment of a task is which comment on the repository's hub.

use crate::db::{now_rfc3339, Db};
use anyhow::Result;
use hulahoop_entity::hub_issue_comments::{ActiveModel, Column};
use hulahoop_entity::prelude::HubIssueComments;
use sea_orm::ActiveValue::Set;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use std::collections::HashMap;
use uuid::Uuid;

mod rows;

pub use rows::HubCommentMap;

/// A comment's tie to its hub comment, to store.
pub struct NewCommentMap<'a> {
    pub comment_id: Uuid,
    pub issue_id: Uuid,
    pub repo_id: Uuid,
    /// The hub's id of the comment, such as `github-812`.
    pub hub_ref: &'a str,
    /// The side that wrote it: `hub` or `hulahoop`.
    pub created_by: &'a str,
    pub author_login: &'a str,
    /// Its author is not one of the repository's own people.
    pub outside: bool,
}

/// Every read and write of the comment ties. It holds the database.
pub struct HubIssueCommentService<'a> {
    db: &'a Db,
}

impl<'a> HubIssueCommentService<'a> {
    /// A service over `db`.
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// Stores a tie, in the transaction that stores its comment. A second one
    /// for the comment or for the hub comment is the database's error.
    pub async fn map_in<C: ConnectionTrait>(connection: &C, new: NewCommentMap<'_>) -> Result<()> {
        let row = ActiveModel {
            comment_id: Set(new.comment_id),
            issue_id: Set(new.issue_id),
            repo_id: Set(new.repo_id),
            hub_ref: Set(new.hub_ref.to_string()),
            created_by: Set(new.created_by.to_string()),
            author_login: Set(new.author_login.to_string()),
            outside: Set(i64::from(new.outside)),
            created_at: Set(now_rfc3339()),
        };
        HubIssueComments::insert(row)
            .exec_without_returning(connection)
            .await?;
        Ok(())
    }

    /// Whether the repository's hub comment is a comment here already.
    pub async fn known(&self, repo_id: Uuid, hub_ref: &str) -> Result<bool> {
        let row = HubIssueComments::find()
            .filter(Column::RepoId.eq(repo_id))
            .filter(Column::HubRef.eq(hub_ref))
            .one(&self.db.orm)
            .await?;
        Ok(row.is_some())
    }

    /// The ties of many comments by comment, in one statement. A comment
    /// without one is left out.
    pub async fn of_comments(&self, comment_ids: &[Uuid]) -> Result<HashMap<Uuid, HubCommentMap>> {
        if comment_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = HubIssueComments::find()
            .filter(Column::CommentId.is_in(comment_ids.iter().copied()))
            .all(&self.db.orm)
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.comment_id, HubCommentMap::from(row)))
            .collect())
    }
}

#[cfg(test)]
mod tests;
