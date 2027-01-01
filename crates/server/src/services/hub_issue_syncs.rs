//! What the poll of a repository's hub issues last saw.
//!
//! Every write here is announced to the apps that listen, so a poll that
//! found nothing new must change no row: the updates filter out a row that
//! already holds the values.

use crate::db::Db;
use anyhow::Result;
use hulahoop_entity::hub_issue_syncs::{ActiveModel, Column};
use hulahoop_entity::prelude::HubIssueSyncs;
use sea_orm::sea_query::{Expr, OnConflict};
use sea_orm::ActiveValue::Set;
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter};
use uuid::Uuid;

mod rows;

pub use rows::HubIssueSync;

/// `column` holds something other than `value`. Null needs its own test: SQL
/// answers null, not true, for `null != value`.
fn differs(column: Column, value: &str) -> Condition {
    Condition::any().add(column.is_null()).add(column.ne(value))
}

/// Every read and write of a repository's sync row. It holds the database.
pub struct HubIssueSyncService<'a> {
    db: &'a Db,
}

impl<'a> HubIssueSyncService<'a> {
    /// A service over `db`.
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// The repository's sync; none when it never began.
    pub async fn get(&self, repo_id: Uuid) -> Result<Option<HubIssueSync>> {
        let row = HubIssueSyncs::find_by_id(repo_id).one(&self.db.orm).await?;
        Ok(row.map(HubIssueSync::from))
    }

    /// Notes when the repository's sync began. One that began before keeps
    /// its row, and with it the moment that decides which issues come in.
    pub async fn begin(&self, repo_id: Uuid, at: &str) -> Result<()> {
        let row = ActiveModel {
            repo_id: Set(repo_id),
            started_at: Set(at.to_string()),
            issues_seen_until: Set(None),
            comments_seen_until: Set(None),
            problem: Set(None),
            synced_at: Set(None),
        };
        HubIssueSyncs::insert(row)
            .on_conflict(OnConflict::column(Column::RepoId).do_nothing().to_owned())
            .exec_without_returning(&self.db.orm)
            .await?;
        Ok(())
    }

    /// Moves the cursors that are given, and `synced_at` to `at` when one of
    /// them moved; `None` keeps a cursor. Answers whether anything changed.
    pub async fn advance(
        &self,
        repo_id: Uuid,
        issues_seen_until: Option<&str>,
        comments_seen_until: Option<&str>,
        at: &str,
    ) -> Result<bool> {
        let given = [
            (Column::IssuesSeenUntil, issues_seen_until),
            (Column::CommentsSeenUntil, comments_seen_until),
        ];
        let mut moved = Condition::any();
        let mut update = HubIssueSyncs::update_many()
            .col_expr(Column::SyncedAt, Expr::val(at))
            .filter(Column::RepoId.eq(repo_id));
        for (column, cursor) in given {
            let Some(cursor) = cursor else { continue };
            moved = moved.add(differs(column, cursor));
            update = update.col_expr(column, Expr::val(cursor));
        }
        // An empty condition filters nothing out, so it must not reach the update.
        if moved.is_empty() {
            return Ok(false);
        }
        let updated = update.filter(moved).exec(&self.db.orm).await?;
        Ok(updated.rows_affected > 0)
    }

    /// Notes what stops the sync, or with `None` that nothing does. Answers
    /// whether that changed.
    pub async fn set_problem(&self, repo_id: Uuid, problem: Option<&str>) -> Result<bool> {
        let changed = match problem {
            Some(problem) => differs(Column::Problem, problem),
            None => Condition::all().add(Column::Problem.is_not_null()),
        };
        let updated = HubIssueSyncs::update_many()
            .col_expr(Column::Problem, Expr::val(problem))
            .filter(Column::RepoId.eq(repo_id))
            .filter(changed)
            .exec(&self.db.orm)
            .await?;
        Ok(updated.rows_affected > 0)
    }
}

#[cfg(test)]
mod tests;
