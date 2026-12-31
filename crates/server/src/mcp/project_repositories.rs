//! A project's repositories as `list_projects` gives them: what the app shows
//! on each repository's row.

use crate::engine::Engine;
use crate::services::{RepoService, RunnerJobService};
use anyhow::Result;
use serde_json::{json, Value};
use uuid::Uuid;

/// Each repository of `project`, oldest first: its id, name, GitHub name, base,
/// whether its base has no files, why its last fetch failed, and how its issues
/// are synced.
pub(super) async fn project_repositories(engine: &Engine, project: Uuid) -> Result<Vec<Value>> {
    let jobs = RunnerJobService::new(&engine.db);
    let repos = RepoService::new(&engine.db);
    let mut listed = Vec::new();
    for repo in repos.of_project(project).await? {
        listed.push(json!({
            "id": repo.id,
            "name": repo.name,
            "full_name": repo.full_name(),
            "base": repo.base_bookmark,
            "empty": repo.base_empty,
            "problem": jobs.last_fetch_problem(repo.id).await?,
            "issue_sync": repos.issue_sync(repo.id).await?.as_str(),
        }));
    }
    Ok(listed)
}
