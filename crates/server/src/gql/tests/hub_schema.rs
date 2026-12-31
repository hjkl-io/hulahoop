//! What the hub interface leaves alone in the served schema: a repository the
//! App can reach is still `GithubRepo`, and `Repo` does not serve its hub.

use super::build_schema;
use crate::db::Db;
use crate::engine::Engine;
use std::sync::Arc;
use std::{env, fs};
use uuid::Uuid;

/// The field lines of `type <name>` in `sdl`, without descriptions.
fn fields(sdl: &str, name: &str) -> Vec<String> {
    let (_, rest) = sdl
        .split_once(&format!("\ntype {name} {{\n"))
        .unwrap_or_else(|| panic!("the schema serves no type {name}"));
    let (body, _) = rest.split_once("\n}").unwrap();
    let mut described = false;
    let mut fields = Vec::new();
    for line in body.lines().map(str::trim) {
        if line.starts_with("\"\"\"") {
            described = !described;
        } else if !described && !line.is_empty() {
            fields.push(line.to_string());
        }
    }
    fields
}

#[tokio::test]
async fn the_schema_does_not_show_the_hub() {
    let directory = env::temp_dir().join(format!("hulahoop-hub-gql-{}", Uuid::now_v7()));
    let db = Db::open(&directory).await.unwrap();
    let sdl = build_schema(Arc::new(Engine::new(db))).sdl();
    let _ = fs::remove_dir_all(&directory);

    assert_eq!(
        fields(&sdl, "GithubRepo"),
        [
            "fullName: String!",
            "name: String!",
            "owner: String!",
            "private: Boolean!",
            "archived: Boolean!",
            "defaultBranch: String!",
            "cloneUrl: String!",
        ]
    );
    assert!(!sdl.contains("HubRepo"), "the type keeps its name");
    let repo = fields(&sdl, "Repo");
    assert!(repo.iter().any(|f| f.starts_with("remoteUrl:")), "{repo:?}");
    assert!(!repo.iter().any(|f| f.starts_with("hub:")), "{repo:?}");
}
