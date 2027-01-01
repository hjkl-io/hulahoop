//! What publishing reads of tasks: the ones that should be an issue on their
//! repository's hub and are not, and the ones that are.

use super::inbox::CLOSED;
use super::IssueService;
use crate::model::Issue;
use anyhow::Result;
use hulahoop_entity::prelude::{HubIssues, Issues};
use hulahoop_entity::{hub_issues, issues};
use sea_orm::sea_query::Query;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use uuid::Uuid;

impl IssueService<'_> {
    /// The repository's tasks that should be an issue on its hub and are not:
    /// in a milestone, unfinished, unmerged, without a link. Oldest first.
    pub async fn unpublished_in(&self, repo_id: Uuid, limit: u64) -> Result<Vec<Issue>> {
        let linked = Query::select()
            .column(hub_issues::Column::IssueId)
            .from(HubIssues)
            .to_owned();
        Issues::find()
            .filter(issues::Column::RepoId.eq(repo_id))
            .filter(issues::Column::MilestoneId.is_not_null())
            .filter(issues::Column::Status.is_not_in(CLOSED))
            .filter(issues::Column::MergedAt.is_null())
            .filter(issues::Column::Id.not_in_subquery(linked))
            .order_by_asc(issues::Column::CreatedAt)
            .order_by_asc(issues::Column::Id)
            .limit(limit)
            .all(&self.db.orm)
            .await?
            .into_iter()
            .map(Issue::try_from)
            .collect()
    }

    /// The tasks with these ids, in one statement. A missing one is left out.
    pub async fn by_ids(&self, ids: &[Uuid]) -> Result<Vec<Issue>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        Issues::find()
            .filter(issues::Column::Id.is_in(ids.iter().copied()))
            .all(&self.db.orm)
            .await?
            .into_iter()
            .map(Issue::try_from)
            .collect()
    }
}
