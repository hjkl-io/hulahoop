//! What the milestone tests do to the world beyond publishing: milestones that
//! are renamed and given to tasks, and a second repository on a hub of its own.

use super::world::SyncWorld;
use crate::hub::tests::memory::{MemoryHub, MemoryKind};
use crate::hub::HubMilestone;
use crate::issue_sync::IssueSync;
use crate::model::Issue;
use crate::services::hub_milestones::HubMilestoneLink;
use crate::services::repos::NewRepo;
use crate::services::{HubMilestoneService, IssueService, MilestoneService, RepoService};
use crate::tasks::NewIssue;
use hulahoop_entity::prelude::Repos;
use hulahoop_entity::repos::Column;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use std::sync::Arc;
use uuid::Uuid;

/// The name of the second repository's hub.
const OTHER_HUB: &str = "other-memory";

/// The milestone calls a hub was sent, in order.
pub(super) fn milestone_calls(hub: &MemoryHub) -> Vec<&'static str> {
    let mut calls = hub.calls();
    calls.retain(|call| ["milestones", "create_milestone", "rename_milestone"].contains(call));
    calls
}

/// The titles of the milestones a hub holds, by number.
pub(super) fn milestone_titles(hub: &MemoryHub) -> Vec<String> {
    let held = hub.hub_milestones().into_iter();
    held.map(|milestone| milestone.title).collect()
}

impl SyncWorld {
    /// The milestone of this title on the world's hub, which must hold it.
    pub(super) fn hub_milestone(&self, title: &str) -> HubMilestone {
        let held = self.hub().hub_milestones();
        let found = held.into_iter().find(|milestone| milestone.title == title);
        found.unwrap_or_else(|| panic!("the hub has no milestone `{title}`"))
    }

    /// Gives a task a milestone or takes it away, as a person's choice does.
    pub(super) async fn give(&self, task: Uuid, milestone: Option<Uuid>) {
        IssueService::new(&self.base.engine.db)
            .set_milestone(task, milestone)
            .await
            .unwrap();
    }

    pub(super) async fn rename(&self, milestone: Uuid, title: &str) {
        MilestoneService::new(&self.base.engine.db)
            .update(milestone, Some(title.into()), None, None, None)
            .await
            .unwrap();
    }

    /// Which hub milestones a repository's milestones are, by number.
    pub(super) async fn hub_milestones_of(&self, repo: Uuid) -> Vec<HubMilestoneLink> {
        let rows = HubMilestoneService::new(&self.base.engine.db)
            .in_repo(repo)
            .await
            .unwrap();
        rows.into_iter().map(|(link, _)| link).collect()
    }

    /// Files a Backlog task in a repository of the world's project.
    pub(super) async fn task_in(&self, repo: Uuid, title: &str, milestone: Uuid) -> Issue {
        let new = NewIssue {
            repo_id: Some(repo),
            project_id: self.base.task().await.project_id,
            title: title.into(),
            milestone_id: Some(milestone),
            ..NewIssue::default()
        };
        self.base.engine.create_issue(new).await.unwrap()
    }

    /// A second repository of the world's project, on Two-way, and the hub it
    /// is on: a memory hub holds the issues of one repository.
    pub(super) async fn other_repo(&mut self) -> (Uuid, Arc<MemoryHub>) {
        let hub = Arc::new(MemoryHub::default());
        let kind = MemoryKind(hub.clone(), OTHER_HUB);
        self.base.engine.hubs.add(Arc::new(kind));
        let engine = &self.base.engine;
        let repos = RepoService::new(&engine.db);
        let repo = repos
            .create(NewRepo {
                project_id: self.base.task().await.project_id.unwrap(),
                name: "gadgets",
                remote_url: "memory://acme/gadgets",
                vcs: "jj",
                base_bookmark: "main",
            })
            .await
            .unwrap();
        repos.mark_onboarded(repo).await.unwrap();
        Repos::update_many()
            .col_expr(Column::Hub, Expr::value(OTHER_HUB))
            .filter(Column::Id.eq(repo))
            .exec(&engine.db.orm)
            .await
            .unwrap();
        let user = self.user().await;
        engine
            .set_issue_sync(user, repo, IssueSync::TwoWay)
            .await
            .unwrap();
        (repo, hub)
    }
}
