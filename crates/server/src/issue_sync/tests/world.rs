//! A repository on the memory hub, its issue sync, and what a poll made of
//! the hub's issues. Rounds are run by hand; nothing waits for the loop.

use crate::hub::tests::memory::MemoryHub;
use crate::hub::tests::memory_world::{memory_world, MemoryWorld};
use crate::issue_sync::IssueSync;
use crate::model::{Comment, Issue, Repo};
use crate::services::hub_issue_syncs::HubIssueSync;
use crate::services::hub_issues::HubIssueLink;
use crate::services::issues::TextField;
use crate::services::{
    CommentService, HubIssueService, HubIssueSyncService, IssueService, MilestoneService,
    RepoService, RunService,
};
use crate::tasks::NewIssue;
use tokio::sync::OnceCell;
use uuid::Uuid;

/// Who files issues without being anybody in the workspace.
pub(super) const STRANGER: &str = "octocat";

pub(super) struct SyncWorld {
    /// It has a task of its own, which is no hub issue.
    pub(super) base: MemoryWorld,
    pub(super) workspace: Uuid,
    /// The milestone `Beta`, once a test asked for it.
    beta: OnceCell<Uuid>,
}

/// The world with the repository's sync on Inbound.
pub(super) async fn sync_world() -> SyncWorld {
    let world = quiet_world().await;
    world.set(IssueSync::Inbound).await;
    world
}

/// The world with the repository's sync on Two-way.
pub(super) async fn two_way_world() -> SyncWorld {
    let world = quiet_world().await;
    world.set(IssueSync::TwoWay).await;
    world
}

/// The world before anyone chose a sync mode.
pub(super) async fn quiet_world() -> SyncWorld {
    let base = memory_world().await;
    let workspace = base.task().await.workspace_id;
    SyncWorld {
        base,
        workspace,
        beta: OnceCell::new(),
    }
}

impl SyncWorld {
    pub(super) fn hub(&self) -> &MemoryHub {
        &self.base.hub
    }

    pub(super) async fn user(&self) -> Uuid {
        self.base.engine.db.local_user_id().await.unwrap()
    }

    /// The owner chooses the repository's sync mode.
    pub(super) async fn set(&self, mode: IssueSync) {
        let user = self.user().await;
        self.base
            .engine
            .set_issue_sync(user, self.base.repo, mode)
            .await
            .unwrap();
    }

    /// The workspace's milestone `Beta`, the same one every time.
    pub(super) async fn milestone(&self) -> Uuid {
        *self.beta.get_or_init(|| self.milestone_named("Beta")).await
    }

    /// Another milestone of the workspace. Titles are not unique.
    pub(super) async fn milestone_named(&self, title: &str) -> Uuid {
        MilestoneService::new(&self.base.engine.db)
            .create(self.workspace, None, title.into(), String::new(), None)
            .await
            .unwrap()
            .id
    }

    /// Files a Backlog task in the world's repository.
    pub(super) async fn write_task(
        &self,
        title: &str,
        body: &str,
        milestone_id: Option<Uuid>,
    ) -> Issue {
        let new = NewIssue {
            repo_id: Some(self.base.repo),
            project_id: self.base.task().await.project_id,
            title: title.into(),
            body: body.into(),
            milestone_id,
            ..NewIssue::default()
        };
        self.base.engine.create_issue(new).await.unwrap()
    }

    /// Files a task that waits to be published.
    pub(super) async fn planned_task(&self, title: &str, body: &str) -> Issue {
        let milestone = self.milestone().await;
        self.write_task(title, body, Some(milestone)).await
    }

    /// Changes a task's title or description, as a person's edit does.
    pub(super) async fn edit_task(&self, id: Uuid, field: TextField, text: &str) {
        IssueService::new(&self.base.engine.db)
            .set_text(id, field, text)
            .await
            .unwrap();
    }

    /// The link of a task, if it is an issue on the hub.
    pub(super) async fn link_of(&self, issue: Uuid) -> Option<HubIssueLink> {
        HubIssueService::new(&self.base.engine.db)
            .of_issue(issue)
            .await
            .unwrap()
    }

    /// The issue writes the hub was sent, in order.
    pub(super) fn writes(&self) -> Vec<&'static str> {
        let mut calls = self.hub().calls();
        calls.retain(|call| ["create_issue", "change_issue", "comment_on_issue"].contains(call));
        calls
    }

    /// One round over every syncing repository.
    pub(super) async fn round(&self) {
        self.base.engine.sync_issues(None).await.unwrap();
    }

    /// Every task but the world's own, oldest first.
    pub(super) async fn tasks(&self) -> Vec<Issue> {
        let ids: Vec<Uuid> =
            sqlx::query_scalar("select id from issues where id <> ? order by number")
                .bind(self.base.issue)
                .fetch_all(&self.base.engine.db.pool)
                .await
                .unwrap();
        let mut tasks = Vec::new();
        for id in ids {
            tasks.push(self.task(id).await);
        }
        tasks
    }

    pub(super) async fn titles(&self) -> Vec<String> {
        let tasks = self.tasks().await;
        tasks.into_iter().map(|task| task.title).collect()
    }

    pub(super) async fn task(&self, id: Uuid) -> Issue {
        IssueService::new(&self.base.engine.db)
            .get(id)
            .await
            .unwrap()
    }

    /// The link of hub issue `number`, if it came in.
    pub(super) async fn find_link(&self, number: i64) -> Option<HubIssueLink> {
        HubIssueService::new(&self.base.engine.db)
            .by_number(self.base.repo, number)
            .await
            .unwrap()
    }

    /// The link of hub issue `number`, which must have come in.
    pub(super) async fn link(&self, number: i64) -> HubIssueLink {
        self.find_link(number)
            .await
            .unwrap_or_else(|| panic!("issue #{number} did not come in"))
    }

    /// The comments of a task, oldest first.
    pub(super) async fn comments(&self, issue: Uuid) -> Vec<Comment> {
        CommentService::new(&self.base.engine.db)
            .thread(issue, false)
            .await
            .unwrap()
    }

    /// Who wrote each comment of a task, and what it says.
    pub(super) async fn said(&self, issue: Uuid) -> Vec<(String, String)> {
        let comments = self.comments(issue).await;
        comments
            .into_iter()
            .map(|comment| (comment.author_type, comment.body))
            .collect()
    }

    pub(super) async fn runs(&self, issue: Uuid) -> usize {
        let runs = RunService::new(&self.base.engine.db).of_issue(issue).await;
        runs.unwrap().len()
    }

    pub(super) async fn find_sync(&self) -> Option<HubIssueSync> {
        HubIssueSyncService::new(&self.base.engine.db)
            .get(self.base.repo)
            .await
            .unwrap()
    }

    pub(super) async fn sync(&self) -> HubIssueSync {
        self.find_sync().await.expect("the sync has begun")
    }

    pub(super) async fn repo(&self) -> Repo {
        RepoService::new(&self.base.engine.db)
            .get(self.base.repo)
            .await
            .unwrap()
    }

    /// What `issueSyncProblem` answers.
    pub(super) async fn problem(&self) -> Option<String> {
        let repo = self.repo().await;
        self.base.engine.issue_sync_problem(&repo).await.unwrap()
    }

    /// Runs a statement no service has, such as one that breaks a table.
    pub(super) async fn execute(&self, statement: &'static str) {
        sqlx::query(statement)
            .execute(&self.base.engine.db.pool)
            .await
            .unwrap();
    }
}

/// What the server notes on a task, as [`SyncWorld::said`] gives it.
pub(super) fn noted(body: &str) -> (String, String) {
    ("server".into(), body.into())
}

/// The text a task's issue is to hold, written out as the hub stores it.
pub(super) fn issue_text(task: &Issue) -> String {
    format!(
        "{}\n\n---\nHulahoop task `{}`\n<!-- hulahoop-task: {} -->",
        task.body, task.issue_key, task.id
    )
}
