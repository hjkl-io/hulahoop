//! Acceptance tests for "Sync issues" on each repository row: the stored mode as GraphQL gives and sets it.
//!
//! The contract these tests fix:
//! - `Repo.issueSync` is `off` until an owner sets it with
//!   `setRepoIssueSync(id, mode)`, which answers the repository.
//! - The modes are `off`, `two_way` and `inbound`; any other word is refused
//!   with a sentence that names them.
//! - Two-way and Inbound need a remote the repository's hub can read; Off
//!   never does.
//! - `Repo.issueSyncProblem` says when the hub has no login, whatever the mode.
//! - A refused call changes nothing.

use anyhow::Result;
use async_graphql::Request;
use async_trait::async_trait;
use hulahoop_server::auth::CurrentUser;
use hulahoop_server::db::Db;
use hulahoop_server::engine::Engine;
use hulahoop_server::gql;
use hulahoop_server::hub::{Hub, HubKind, HubLogin, HubRepo, TokenUse};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::{env, fs};
use uuid::Uuid;

/// The kind of hub that has a login, by the name its rows hold.
const SIGNED_IN: &str = "signed-in";

const NOT_CONNECTED: &str = "GitHub is not connected. Connect it in Connectors.";

/// A hub Hulahoop has a login on: remotes read `signed-in://owner/name`.
struct SignedInKind;

#[async_trait]
impl HubKind for SignedInKind {
    fn name(&self) -> &'static str {
        SIGNED_IN
    }

    fn split_remote(&self, remote: &str) -> Option<(String, String)> {
        let (owner, name) = remote.strip_prefix("signed-in://")?.split_once('/')?;
        Some((owner.to_string(), name.to_string()))
    }

    fn client(&self, _: &Engine, _: &str) -> Arc<dyn Hub> {
        panic!("choosing a sync mode asks the hub nothing")
    }

    async fn login(&self, _: &Engine) -> Result<Option<Arc<dyn HubLogin>>> {
        Ok(Some(Arc::new(Login)))
    }
}

struct Login;

#[async_trait]
impl HubLogin for Login {
    async fn repositories(&self) -> Result<Vec<HubRepo>> {
        Ok(Vec::new())
    }

    async fn token(&self, _: &str, _: &str, _: TokenUse) -> Result<String> {
        panic!("choosing a sync mode needs no token")
    }

    fn job_grant(&self) -> Result<String> {
        panic!("choosing a sync mode starts no job")
    }

    fn bot_login(&self) -> Option<String> {
        None
    }
}

struct Fixture {
    engine: Arc<Engine>,
    dir: PathBuf,
    workspace: Uuid,
    owner: Uuid,
    /// On GitHub, which has no App stored.
    hosted: Uuid,
    /// `local`, cloned from a path on this machine.
    local: Uuid,
    /// On the hub Hulahoop has a login on.
    signed_in: Uuid,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

async fn fixture() -> Fixture {
    let dir = env::temp_dir().join(format!("hulahoop-issue-sync-{}", Uuid::now_v7()));
    let db = Db::open(&dir).await.unwrap();
    let workspace = db.seed_local().await.unwrap();
    let owner = db.local_user_id().await.unwrap();
    let project = Uuid::now_v7();
    sqlx::query("insert into projects (id, workspace_id, name, prefix, created_at) values (?, ?, 'Shop', 'SHP', '2026-01-01T00:00:00Z')")
        .bind(project)
        .bind(workspace)
        .execute(&db.pool)
        .await
        .unwrap();
    let (hosted, local, signed_in) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    for (id, name, remote, hub) in [
        (
            hosted,
            "hosted",
            "https://github.com/acme/hosted.git",
            "github",
        ),
        (local, "local", "/srv/local", "github"),
        (signed_in, "signed", "signed-in://acme/signed", SIGNED_IN),
    ] {
        sqlx::query("insert into repos (id, project_id, name, remote_url, hub, contract_version, created_at) values (?, ?, ?, ?, ?, '1', '2026-01-01T00:00:00Z')")
            .bind(id)
            .bind(project)
            .bind(name)
            .bind(remote)
            .bind(hub)
            .execute(&db.pool)
            .await
            .unwrap();
    }
    let mut engine = Engine::new(db);
    engine.hubs.add(Arc::new(SignedInKind));
    Fixture {
        engine: Arc::new(engine),
        dir,
        workspace,
        owner,
        hosted,
        local,
        signed_in,
    }
}

impl Fixture {
    /// A person of the workspace who is not an owner.
    async fn member(&self) -> Uuid {
        let member = Uuid::now_v7();
        let pool = &self.engine.db.pool;
        sqlx::query("insert into users (id, email, name, created_at) values (?, 'bo@example.com', 'Bo', '2026-01-01T00:00:00Z')")
            .bind(member)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "insert into workspace_members (workspace_id, user_id, role) values (?, ?, 'member')",
        )
        .bind(self.workspace)
        .bind(member)
        .execute(pool)
        .await
        .unwrap();
        member
    }

    async fn gql(&self, user: Uuid, query: String) -> Result<Value, String> {
        let request = Request::new(query).data(CurrentUser { id: user });
        let schema = gql::build_schema(self.engine.clone());
        let response = schema.execute(request).await;
        if let Some(error) = response.errors.first() {
            return Err(error.message.clone());
        }
        Ok(response.data.into_json().unwrap())
    }

    /// Sets the mode as the app does: the mode it answers, or the refusal.
    async fn set(&self, user: Uuid, repo: Uuid, mode: &str) -> Result<Value, String> {
        let mutation = format!(
            r#"mutation {{ setRepoIssueSync(id: "{repo}", mode: "{mode}") {{ id issueSync }} }}"#
        );
        let answer = self.gql(user, mutation).await?;
        assert_eq!(answer["setRepoIssueSync"]["id"], json!(repo));
        Ok(answer["setRepoIssueSync"]["issueSync"].clone())
    }

    /// `field` of `repo`, as the projects query gives it.
    async fn read(&self, repo: Uuid, field: &str) -> Value {
        let query = format!(
            r#"{{ projects(workspaceId: "{}") {{ repos {{ id {field} }} }} }}"#,
            self.workspace
        );
        let answer = self.gql(self.owner, query).await.unwrap();
        answer["projects"][0]["repos"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == json!(repo))
            .unwrap_or_else(|| panic!("{repo} is missing: {answer}"))[field]
            .clone()
    }

    async fn mode(&self, repo: Uuid) -> Value {
        self.read(repo, "issueSync").await
    }
}

#[tokio::test]
async fn the_owner_sets_inbound_on_a_repository_that_started_off() {
    let f = fixture().await;
    assert_eq!(f.mode(f.hosted).await, "off");
    assert_eq!(
        f.set(f.owner, f.hosted, "inbound").await.unwrap(),
        "inbound"
    );
    assert_eq!(f.mode(f.hosted).await, "inbound");
    assert_eq!(f.mode(f.local).await, "off", "only that repository changes");
    assert_eq!(f.set(f.owner, f.hosted, "off").await.unwrap(), "off");
    assert_eq!(f.mode(f.hosted).await, "off");
}

#[tokio::test]
async fn the_owner_sets_two_way_and_back() {
    let f = fixture().await;
    for mode in ["two_way", "inbound", "two_way", "off"] {
        assert_eq!(f.set(f.owner, f.signed_in, mode).await.unwrap(), mode);
        assert_eq!(f.mode(f.signed_in).await, mode);
    }
    assert_eq!(
        f.mode(f.hosted).await,
        "off",
        "only that repository changes"
    );
}

#[tokio::test]
async fn someone_who_is_not_the_owner_is_refused() {
    let f = fixture().await;
    let member = f.member().await;
    for mode in ["inbound", "two_way"] {
        assert_eq!(
            f.set(member, f.hosted, mode).await,
            Err("only an owner can do that".into())
        );
    }
    assert_eq!(f.mode(f.hosted).await, "off");
}

#[tokio::test]
async fn an_unknown_word_is_refused_with_the_words_there_are() {
    let f = fixture().await;
    for word in ["sideways", "Two_way", "Inbound", " off", ""] {
        assert_eq!(
            f.set(f.owner, f.hosted, word).await,
            Err(format!(
                "`{word}` is not a sync mode: off, two_way or inbound."
            ))
        );
    }
    assert_eq!(f.mode(f.hosted).await, "off");
}

#[tokio::test]
async fn inbound_and_two_way_need_a_remote_on_a_hub_and_off_does_not() {
    let f = fixture().await;
    for mode in ["inbound", "two_way"] {
        assert_eq!(
            f.set(f.owner, f.local, mode).await,
            Err("`local` has no remote on a code hub, so it has no issues to sync.".into())
        );
    }
    assert_eq!(f.mode(f.local).await, "off");
    assert_eq!(f.set(f.owner, f.local, "off").await.unwrap(), "off");
}

#[tokio::test]
async fn a_repository_that_does_not_exist_is_refused() {
    let f = fixture().await;
    let nowhere = Uuid::now_v7();
    assert_eq!(
        f.set(f.owner, nowhere, "inbound").await,
        Err(format!("repository {nowhere} not found"))
    );
}

#[tokio::test]
async fn the_problem_says_github_is_not_connected_until_the_hub_has_a_login() {
    let f = fixture().await;
    assert_eq!(f.read(f.hosted, "issueSyncProblem").await, NOT_CONNECTED);
    assert_eq!(f.read(f.signed_in, "issueSyncProblem").await, Value::Null);

    // The mode does not decide it: the app chooses when to show it.
    f.set(f.owner, f.hosted, "inbound").await.unwrap();
    f.set(f.owner, f.signed_in, "inbound").await.unwrap();
    assert_eq!(f.read(f.hosted, "issueSyncProblem").await, NOT_CONNECTED);
    assert_eq!(f.read(f.signed_in, "issueSyncProblem").await, Value::Null);
}
