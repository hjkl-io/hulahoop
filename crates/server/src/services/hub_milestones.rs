//! Which milestone on a repository's hub a milestone is. A hub's milestones
//! belong to one repository, so a milestone has a row for each.

use crate::db::{now_rfc3339, Db};
use anyhow::Result;
use hulahoop_entity::hub_milestones::{ActiveModel, Column};
use hulahoop_entity::prelude::{HubMilestones, Milestones, Repos};
use sea_orm::sea_query::Expr;
use sea_orm::ActiveValue::Set;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use uuid::Uuid;

mod rows;

pub use rows::HubMilestoneLink;

/// A row to store.
pub struct NewHubMilestone<'a> {
    pub milestone_id: Uuid,
    pub repo_id: Uuid,
    /// The milestone's number on the hub.
    pub number: i64,
    pub url: &'a str,
    /// The name the hub holds it under.
    pub title: &'a str,
}

/// Every read and write of the hub milestones. It holds the database.
pub struct HubMilestoneService<'a> {
    db: &'a Db,
}

impl<'a> HubMilestoneService<'a> {
    /// A service over `db`.
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// Stores which hub milestone a milestone is in a repository. A second row
    /// for the pair or for the hub milestone is the database's error.
    pub async fn link(&self, new: NewHubMilestone<'_>) -> Result<()> {
        let row = ActiveModel {
            milestone_id: Set(new.milestone_id),
            repo_id: Set(new.repo_id),
            number: Set(new.number),
            url: Set(new.url.to_string()),
            title: Set(new.title.to_string()),
            created_at: Set(now_rfc3339()),
        };
        HubMilestones::insert(row)
            .exec_without_returning(&self.db.orm)
            .await?;
        Ok(())
    }

    /// The repository's hub milestones by number, each with the name its
    /// milestone has now.
    pub async fn in_repo(&self, repo_id: Uuid) -> Result<Vec<(HubMilestoneLink, String)>> {
        let rows = HubMilestones::find()
            .find_also_related(Milestones)
            .filter(Column::RepoId.eq(repo_id))
            .order_by_asc(Column::Number)
            .all(&self.db.orm)
            .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(row, milestone)| Some((row.into(), milestone?.title)))
            .collect())
    }

    /// The hub milestones a milestone is, oldest first, each with its
    /// repository's name.
    pub async fn of_milestone(
        &self,
        milestone_id: Uuid,
    ) -> Result<Vec<(HubMilestoneLink, String)>> {
        let rows = HubMilestones::find()
            .find_also_related(Repos)
            .filter(Column::MilestoneId.eq(milestone_id))
            .order_by_asc(Column::CreatedAt)
            .order_by_asc(Column::RepoId)
            .all(&self.db.orm)
            .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(row, repo)| Some((row.into(), repo?.name)))
            .collect())
    }

    /// Records the name last sent.
    pub async fn set_title(&self, milestone_id: Uuid, repo_id: Uuid, title: &str) -> Result<()> {
        HubMilestones::update_many()
            .col_expr(Column::Title, Expr::val(title))
            .filter(Column::MilestoneId.eq(milestone_id))
            .filter(Column::RepoId.eq(repo_id))
            .exec(&self.db.orm)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
