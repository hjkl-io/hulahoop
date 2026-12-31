//! The runner is told which kind of hub a repository is on.

use super::claim_spec::plan_fixture;
use super::{build_job_spec, build_run_spec};
use crate::db::Db;
use crate::services::projects::NewProject;
use crate::services::repos::NewRepo;
use crate::services::{ProjectService, RepoService, RunService, RunnerJobService};
use hulahoop_entity::prelude::{Issues, Runs};
use hulahoop_entity::{issues, runs};
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use std::fs;
use uuid::Uuid;

/// Puts the task and its run in a new project's one repository.
async fn link_repo(db: &Db, workspace: Uuid, issue: Uuid, run: Uuid) -> Uuid {
    let project = Uuid::now_v7();
    ProjectService::create_in(
        &db.orm,
        NewProject {
            id: project,
            workspace_id: workspace,
            name: "Web",
            prefix: "WEB",
            color: "#336699",
        },
    )
    .await
    .unwrap();
    let repo = RepoService::new(db)
        .create(NewRepo {
            project_id: project,
            name: "web",
            remote_url: "/srv/web",
            vcs: "jj",
            base_bookmark: "main",
        })
        .await
        .unwrap();
    Issues::update_many()
        .col_expr(issues::Column::ProjectId, Expr::value(project))
        .col_expr(issues::Column::RepoId, Expr::value(repo))
        .filter(issues::Column::Id.eq(issue))
        .exec(&db.orm)
        .await
        .unwrap();
    Runs::update_many()
        .col_expr(runs::Column::RepoId, Expr::value(repo))
        .col_expr(runs::Column::BaseBookmark, Expr::value("main"))
        .filter(runs::Column::Id.eq(run))
        .exec(&db.orm)
        .await
        .unwrap();
    repo
}

#[tokio::test]
async fn the_run_spec_and_the_job_spec_name_the_hub() {
    let (directory, engine, workspace, issue, run_id, _) = plan_fixture("hub").await;
    let repo = link_repo(&engine.db, workspace, issue, run_id).await;

    let run = RunService::new(&engine.db).get(run_id).await.unwrap();
    let spec = build_run_spec(&engine, &run).await.unwrap();
    assert_eq!(spec["repo_id"], repo.to_string());
    assert_eq!(spec["hub"], "github", "the run spec");

    let jobs = RunnerJobService::new(&engine.db);
    let job = jobs.queue(repo, None, "fetch", json!({})).await.unwrap();
    let job = jobs.get(job).await.unwrap();
    let spec = build_job_spec(&engine, &job).await.unwrap();
    assert_eq!(spec["hub"], "github", "the job spec");
    let _ = fs::remove_dir_all(directory);
}

#[tokio::test]
async fn a_run_with_no_repository_names_no_hub() {
    let (directory, engine, _, _, run_id, _) = plan_fixture("no-hub").await;

    let run = RunService::new(&engine.db).get(run_id).await.unwrap();
    let spec = build_run_spec(&engine, &run).await.unwrap();

    assert_eq!(spec.get("hub"), Some(&Value::Null));
    let _ = fs::remove_dir_all(directory);
}
