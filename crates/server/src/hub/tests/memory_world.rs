//! An engine that knows the memory hub, with one task on a repository there
//! and a fake GitHub that records whatever is asked of it.

use super::memory::{MemoryHub, MemoryKind, ME, MEMORY, TOKEN};
use crate::db::Db;
use crate::engine::Engine;
use crate::issue_sync::IssueSync;
use crate::model::Issue;
use crate::pulls::tests::{fake_github, Shared};
use crate::services::agents::NewAgent;
use crate::services::personal_tokens::NewPersonalToken;
use crate::services::projects::NewProject;
use crate::services::repos::NewRepo;
use crate::services::tests::rows::hub_link;
use crate::services::{
    AgentService, IssueService, PersonalTokenService, ProjectService, RepoService,
};
use crate::tasks::NewIssue;
use hulahoop_core::IssueStatus;
use hulahoop_entity::prelude::Repos;
use hulahoop_entity::repos::Column;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use std::path::PathBuf;
use std::sync::Arc;
use std::{env, fs};
use uuid::Uuid;

const DOC: &str = "# Workflows\n\nTurns: 6\n\n## Backlog\n\nUsers: human\n\nNext: To do\n\n## To do\n\nUsers: human\n\nNext: In progress\n\n## In progress\n\nUsers: @Developer, @Reviewer\n\nNext: In progress - @Reviewer asks @Developer to work on it again\n\nNext: In review\n\n## Blocked\n\nUsers: human\n\nNext: In progress\n\n## In review\n\nUsers: human\n\nNext: Done\n\n## Done\n\nUsers: human\n\nNext: none\n";

/// The world: `issue` is in progress and its Developer's turn is queued.
pub(crate) struct MemoryWorld {
    pub(crate) engine: Engine,
    pub(crate) hub: Arc<MemoryHub>,
    pub(crate) github: Shared,
    pub(crate) repo: Uuid,
    pub(crate) issue: Uuid,
    pub(crate) developer: Uuid,
    pub(crate) reviewer: Uuid,
    directory: PathBuf,
}

impl MemoryWorld {
    pub(crate) async fn task(&self) -> Issue {
        IssueService::new(&self.engine.db)
            .get(self.issue)
            .await
            .unwrap()
    }

    /// An engine a schema can share, over the world's database and hubs.
    pub(crate) async fn shared_engine(&self) -> Arc<Engine> {
        let world = &self.engine;
        let mut engine = Engine::new(Db::open(&world.db.data_dir).await.unwrap());
        engine.github_api.clone_from(&world.github_api);
        for repo in RepoService::new(&world.db).with_remote().await.unwrap() {
            engine.hubs.add(world.hubs.get(&repo.hub).unwrap());
        }
        Arc::new(engine)
    }

    /// Makes the world's task hub issue 8, filed by `octocat`, in a repository
    /// on Inbound. No round has run.
    pub(crate) async fn link_task(&self) {
        let db = &self.engine.db;
        self.hub.file_issue(8, "Widen the widget", None, "octocat");
        hub_link(db, self.issue, self.repo, 8, "hub", false).await;
        let owner = db.local_user_id().await.unwrap();
        self.engine
            .set_issue_sync(owner, self.repo, IssueSync::Inbound)
            .await
            .unwrap();
    }
}

impl Drop for MemoryWorld {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

pub(crate) async fn memory_world() -> MemoryWorld {
    let directory = env::temp_dir().join(format!("hulahoop-memory-hub-{}", Uuid::now_v7()));
    let db = Db::open(&directory).await.unwrap();
    let workspace = db.seed_local().await.unwrap();
    let (project, repo) = memory_repo(&db, workspace).await;
    let developer = ready_agent(&db, workspace, repo, "Developer").await;
    let reviewer = ready_agent(&db, workspace, repo, "Reviewer").await;

    let hub = Arc::new(MemoryHub::default());
    let github = Shared::default();
    let mut engine = Engine::new(db);
    engine.hubs.add(Arc::new(MemoryKind(hub.clone(), MEMORY)));
    engine.github_api = fake_github(github.clone()).await;
    engine.set_workflow(workspace, DOC).await.unwrap();
    store_token(&engine).await;

    let issue = engine
        .create_issue(NewIssue {
            project_id: Some(project),
            title: "Widen the widget".into(),
            ..NewIssue::default()
        })
        .await
        .unwrap()
        .id;
    engine
        .move_to(issue, IssueStatus::InProgress)
        .await
        .unwrap();
    MemoryWorld {
        engine,
        hub,
        github,
        repo,
        issue,
        developer,
        reviewer,
        directory,
    }
}

/// A project and its onboarded repository at `memory://acme/widgets`, the
/// repository's row naming the hub.
async fn memory_repo(db: &Db, workspace: Uuid) -> (Uuid, Uuid) {
    let project = Uuid::now_v7();
    ProjectService::create_in(
        &db.orm,
        NewProject {
            id: project,
            workspace_id: workspace,
            name: "Widgets",
            prefix: "WID",
            color: "#336699",
        },
    )
    .await
    .unwrap();
    let repos = RepoService::new(db);
    let repo = repos
        .create(NewRepo {
            project_id: project,
            name: "widgets",
            remote_url: "memory://acme/widgets",
            vcs: "jj",
            base_bookmark: "main",
        })
        .await
        .unwrap();
    repos.mark_onboarded(repo).await.unwrap();
    Repos::update_many()
        .col_expr(Column::Hub, Expr::value(MEMORY))
        .filter(Column::Id.eq(repo))
        .exec(&db.orm)
        .await
        .unwrap();
    (project, repo)
}

/// An agent that passed its probe on the repository, so its turns start.
async fn ready_agent(db: &Db, workspace: Uuid, repo: Uuid, name: &str) -> Uuid {
    let agents = AgentService::new(db);
    let agent = agents
        .create(NewAgent {
            workspace_id: workspace,
            name,
            adapter: "pi",
            model: "model-x",
            connector: None,
        })
        .await
        .unwrap()
        .id;
    agents
        .record_preflight(agent, repo, true, "ok")
        .await
        .unwrap();
    agent
}

/// The person's token for the memory hub; they have none for GitHub.
async fn store_token(engine: &Engine) {
    let sealed = engine.vault().unwrap().seal_string(TOKEN).unwrap();
    let user = engine.db.local_user_id().await.unwrap();
    PersonalTokenService::new(&engine.db)
        .store(
            user,
            MEMORY,
            NewPersonalToken {
                secret_ciphertext: &sealed,
                login: ME,
                name: None,
                avatar_url: None,
                token_hint: "…1234",
                problems: "[]",
                validated_at: "2026-01-01T00:00:00+00:00",
            },
        )
        .await
        .unwrap();
}
