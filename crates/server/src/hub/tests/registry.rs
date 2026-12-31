//! The registry finds a kind of hub by the name a row holds.

use crate::db::Db;
use crate::engine::Engine;
use crate::hub::{Hub, HubKind, HubLogin, Hubs};
use anyhow::Result;
use async_trait::async_trait;
use std::sync::Arc;
use std::{env, fs};
use uuid::Uuid;

/// A kind that takes GitHub's name and reads every remote as its own.
struct Impostor;

#[async_trait]
impl HubKind for Impostor {
    fn name(&self) -> &'static str {
        "github"
    }

    fn split_remote(&self, _remote: &str) -> Option<(String, String)> {
        Some(("anyone".into(), "anything".into()))
    }

    fn client(&self, _engine: &Engine, _token: &str) -> Arc<dyn Hub> {
        unreachable!("no test asks this kind for a client")
    }

    async fn login(&self, _engine: &Engine) -> Result<Option<Arc<dyn HubLogin>>> {
        Ok(None)
    }
}

#[test]
fn github_is_there_from_the_start() {
    let hubs = Hubs::default();
    let kind = hubs.get("github").unwrap();
    assert_eq!(kind.name(), "github");
    assert_eq!(
        kind.split_remote("https://github.com/acme/widgets"),
        Some(("acme".to_string(), "widgets".to_string()))
    );
}

#[test]
fn an_unknown_name_is_refused_by_name() {
    let refusal = Hubs::default().get("gitlab").err().unwrap();
    assert_eq!(refusal.to_string(), "no hub is called `gitlab`");
}

#[test]
fn a_kind_added_under_a_taken_name_replaces_it() {
    let mut hubs = Hubs::default();
    hubs.add(Arc::new(Impostor));
    let kind = hubs.get("github").unwrap();
    assert!(kind.split_remote("not a remote").is_some());
}

#[tokio::test]
async fn the_engine_holds_github() {
    let directory = env::temp_dir().join(format!("hulahoop-hubs-{}", Uuid::now_v7()));
    let engine = Engine::new(Db::open(&directory).await.unwrap());
    assert_eq!(engine.hubs.get("github").unwrap().name(), "github");
    let _ = fs::remove_dir_all(directory);
}
