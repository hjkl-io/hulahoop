//! The link between a task and the issue it is on the repository's hub.

use crate::db::{now_rfc3339, Db};
use anyhow::Result;
use hulahoop_entity::hub_issues::{ActiveModel, Column};
use hulahoop_entity::prelude::HubIssues;
use sea_orm::sea_query::Expr;
use sea_orm::ActiveValue::Set;
use sea_orm::{ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder};
use std::collections::HashMap;
use uuid::Uuid;

mod rows;

pub use rows::HubIssueLink;

/// `created_by` of an issue or comment somebody wrote on the hub.
pub const BY_HUB: &str = "hub";
/// `created_by` of an issue or comment Hulahoop published to the hub.
pub const BY_HULAHOOP: &str = "hulahoop";

/// A link to store.
pub struct NewLink<'a> {
    pub issue_id: Uuid,
    pub repo_id: Uuid,
    /// The issue's number on the hub.
    pub number: i64,
    pub url: &'a str,
    /// The side that created it: [`BY_HUB`] or [`BY_HULAHOOP`].
    pub created_by: &'a str,
    pub author_login: &'a str,
    /// Its author is not one of the repository's own people.
    pub outside: bool,
    /// `open` or `closed`.
    pub state: &'a str,
    /// SHA-256 hex of the title, a newline and the description as imported.
    /// For an issue Hulahoop created: of the title and the issue text as last
    /// sent.
    pub text_seen: &'a str,
    pub hub_updated_at: Option<&'a str>,
    /// The hub milestone Hulahoop attached it to.
    pub milestone_number: Option<i64>,
}

/// From outside, and no person has accepted it yet.
fn unaccepted() -> Condition {
    Condition::all()
        .add(Column::Outside.eq(1))
        .add(Column::AcceptedAt.is_null())
}

/// Every read and write of the links. It holds the database.
pub struct HubIssueService<'a> {
    db: &'a Db,
}

impl<'a> HubIssueService<'a> {
    /// A service over `db`.
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// Stores a link, in the transaction that files its task. A second link
    /// for the task or for the hub issue is the database's error.
    pub async fn link_in<C: ConnectionTrait>(connection: &C, new: NewLink<'_>) -> Result<()> {
        let row = ActiveModel {
            issue_id: Set(new.issue_id),
            repo_id: Set(new.repo_id),
            number: Set(new.number),
            url: Set(new.url.to_string()),
            created_by: Set(new.created_by.to_string()),
            author_login: Set(new.author_login.to_string()),
            outside: Set(i64::from(new.outside)),
            accepted_at: Set(None),
            accepted_by: Set(None),
            state: Set(new.state.to_string()),
            text_seen: Set(new.text_seen.to_string()),
            hub_updated_at: Set(new.hub_updated_at.map(str::to_string)),
            created_at: Set(now_rfc3339()),
            milestone_number: Set(new.milestone_number),
            close_sent_at: Set(None),
        };
        HubIssues::insert(row)
            .exec_without_returning(connection)
            .await?;
        Ok(())
    }

    /// The task's link; none for a task that is no hub issue.
    pub async fn of_issue(&self, issue_id: Uuid) -> Result<Option<HubIssueLink>> {
        let row = HubIssues::find_by_id(issue_id).one(&self.db.orm).await?;
        Ok(row.map(HubIssueLink::from))
    }

    /// The links of many tasks by task, in one statement. A task without one
    /// is left out.
    pub async fn of_issues(&self, issue_ids: &[Uuid]) -> Result<HashMap<Uuid, HubIssueLink>> {
        if issue_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = HubIssues::find()
            .filter(Column::IssueId.is_in(issue_ids.iter().copied()))
            .all(&self.db.orm)
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.issue_id, HubIssueLink::from(row)))
            .collect())
    }

    /// The link of the repository's hub issue with this number.
    pub async fn by_number(&self, repo_id: Uuid, number: i64) -> Result<Option<HubIssueLink>> {
        let row = HubIssues::find()
            .filter(Column::RepoId.eq(repo_id))
            .filter(Column::Number.eq(number))
            .one(&self.db.orm)
            .await?;
        Ok(row.map(HubIssueLink::from))
    }

    /// Every link of this repository, by number.
    pub async fn in_repo(&self, repo_id: Uuid) -> Result<Vec<HubIssueLink>> {
        let rows = HubIssues::find()
            .filter(Column::RepoId.eq(repo_id))
            .order_by_asc(Column::Number)
            .all(&self.db.orm)
            .await?;
        Ok(rows.into_iter().map(HubIssueLink::from).collect())
    }

    /// Records the text last sent to the issue. `hub_updated_at` is left alone
    /// for `None`.
    pub async fn set_sent(
        &self,
        issue_id: Uuid,
        text_seen: &str,
        hub_updated_at: Option<&str>,
    ) -> Result<()> {
        let mut update = HubIssues::update_many()
            .col_expr(Column::TextSeen, Expr::val(text_seen))
            .filter(Column::IssueId.eq(issue_id));
        if let Some(at) = hub_updated_at {
            update = update.col_expr(Column::HubUpdatedAt, Expr::val(at));
        }
        update.exec(&self.db.orm).await?;
        Ok(())
    }

    /// Records the hub milestone the issue was attached to, `None` for none.
    /// `hub_updated_at` is left alone for `None`.
    pub async fn set_milestone(
        &self,
        issue_id: Uuid,
        number: Option<i64>,
        hub_updated_at: Option<&str>,
    ) -> Result<()> {
        let mut update = HubIssues::update_many()
            .col_expr(Column::MilestoneNumber, Expr::val(number))
            .filter(Column::IssueId.eq(issue_id));
        if let Some(at) = hub_updated_at {
            update = update.col_expr(Column::HubUpdatedAt, Expr::val(at));
        }
        update.exec(&self.db.orm).await?;
        Ok(())
    }

    /// Records that Hulahoop closed the issue at `at`. `hub_updated_at` is left
    /// alone for `None`.
    pub async fn set_closed(
        &self,
        issue_id: Uuid,
        at: &str,
        hub_updated_at: Option<&str>,
    ) -> Result<()> {
        let mut update = HubIssues::update_many()
            .col_expr(Column::State, Expr::val("closed"))
            .col_expr(Column::CloseSentAt, Expr::val(at))
            .filter(Column::IssueId.eq(issue_id));
        if let Some(at) = hub_updated_at {
            update = update.col_expr(Column::HubUpdatedAt, Expr::val(at));
        }
        update.exec(&self.db.orm).await?;
        Ok(())
    }

    /// Records when the close of the task's issue was settled; `None` makes
    /// the task's next finish close it again.
    pub async fn set_close_sent(&self, issue_id: Uuid, at: Option<&str>) -> Result<()> {
        HubIssues::update_many()
            .col_expr(Column::CloseSentAt, Expr::val(at))
            .filter(Column::IssueId.eq(issue_id))
            .exec(&self.db.orm)
            .await?;
        Ok(())
    }

    /// Replaces what was last seen of the issue on the hub.
    pub async fn set_seen(
        &self,
        issue_id: Uuid,
        state: &str,
        text_seen: &str,
        hub_updated_at: Option<&str>,
    ) -> Result<()> {
        HubIssues::update_many()
            .col_expr(Column::State, Expr::val(state))
            .col_expr(Column::TextSeen, Expr::val(text_seen))
            .col_expr(Column::HubUpdatedAt, Expr::val(hub_updated_at))
            .filter(Column::IssueId.eq(issue_id))
            .exec(&self.db.orm)
            .await?;
        Ok(())
    }

    /// A person accepts an issue from outside. `false` when it was not
    /// waiting for that, so the first acceptance stays.
    pub async fn accept(&self, issue_id: Uuid, by: Uuid, at: &str) -> Result<bool> {
        let updated = HubIssues::update_many()
            .col_expr(Column::AcceptedAt, Expr::val(at))
            .col_expr(Column::AcceptedBy, Expr::val(by))
            .filter(Column::IssueId.eq(issue_id))
            .filter(unaccepted())
            .exec(&self.db.orm)
            .await?;
        Ok(updated.rows_affected > 0)
    }

    /// The task's link while it waits for a person to accept it.
    pub async fn awaiting(&self, issue_id: Uuid) -> Result<Option<HubIssueLink>> {
        let row = HubIssues::find_by_id(issue_id)
            .filter(unaccepted())
            .one(&self.db.orm)
            .await?;
        Ok(row.map(HubIssueLink::from))
    }
}

#[cfg(test)]
mod tests;
