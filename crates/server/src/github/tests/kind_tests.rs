//! [`GithubKind`]: its name, how it reads a remote, and the login the stored
//! App gives Hulahoop.

use super::{split_remote, GithubKind, PROVIDER};
use crate::connectors::KIND_GITHUB_APP;
use crate::db::Db;
use crate::engine::Engine;
use crate::hub::{HubKind, TokenUse};
use crate::services::ConnectorService;
use anyhow::Result;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::{env, fs};
use tokio::net::TcpListener;
use uuid::Uuid;

const KEY: &str = include_str!("../../../tests/fixtures/github_app_key.pem");

/// The bodies of the access tokens the fake was asked for.
type Minted = Arc<Mutex<Vec<Value>>>;

async fn engine() -> (Engine, PathBuf) {
    let directory = env::temp_dir().join(format!("hulahoop-github-kind-{}", Uuid::now_v7()));
    let db = Db::open(&directory).await.unwrap();
    (Engine::new(db), directory)
}

async fn store_app(engine: &Engine, key: &str, slug: Option<&str>) {
    let vault = engine.vault().unwrap();
    let payload = json!({
        "app_id": vault.seal_string("123").unwrap(),
        "private_key": vault.seal_string(key).unwrap(),
    });
    ConnectorService::new(&engine.db)
        .store(PROVIDER, KIND_GITHUB_APP, &payload.to_string(), slug)
        .await
        .unwrap();
}

async fn mint(State(minted): State<Minted>, Json(body): Json<Value>) -> Json<Value> {
    minted.lock().unwrap().push(body);
    Json(json!({"token": "ghs_installation"}))
}

/// A fake GitHub with one installation, which records each token it mints.
async fn serve() -> (String, Minted) {
    let minted = Minted::default();
    let app = Router::new()
        .route(
            "/repos/acme/widgets/installation",
            get(|| async { Json(json!({"id": 77})) }),
        )
        .route("/app/installations/77/access_tokens", post(mint))
        .with_state(minted.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (base, minted)
}

#[test]
fn github_s_kind_goes_by_the_name_the_rows_hold() {
    assert_eq!(GithubKind.name(), "github");
}

#[test]
fn a_remote_is_read_as_github_reads_it() {
    let acme = Some(("acme".to_string(), "widgets".to_string()));
    for (remote, read) in [
        ("https://github.com/acme/widgets.git", acme.clone()),
        ("git@github.com:acme/widgets.git", acme),
        ("https://gitlab.com/acme/widgets.git", None),
    ] {
        assert_eq!(GithubKind.split_remote(remote), read, "{remote}");
        assert_eq!(split_remote(remote), read, "{remote}");
    }
}

#[tokio::test]
async fn a_client_asks_the_engines_github() {
    let (mut engine, directory) = engine().await;
    let app = Router::new().route("/user", get(|| async { Json(json!({"login": "ada"})) }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    engine.github_api = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let account = GithubKind.client(&engine, "token").account().await;
    assert_eq!(account.unwrap().login, "ada");
    let _ = fs::remove_dir_all(directory);
}

#[tokio::test]
async fn there_is_no_login_without_a_stored_app() {
    let (engine, directory) = engine().await;
    assert!(GithubKind.login(&engine).await.unwrap().is_none());
    let _ = fs::remove_dir_all(directory);
}

#[tokio::test]
async fn there_is_no_login_when_the_stored_key_cannot_sign() {
    let (engine, directory) = engine().await;
    store_app(&engine, "not a key", Some("hulahoop")).await;
    assert!(GithubKind.login(&engine).await.unwrap().is_none());
    let _ = fs::remove_dir_all(directory);
}

#[tokio::test]
async fn the_login_mints_a_token_as_wide_as_its_use() {
    let (mut engine, directory) = engine().await;
    let (base, minted) = serve().await;
    engine.github_api = base;
    store_app(&engine, KEY, None).await;
    let login = GithubKind.login(&engine).await.unwrap().unwrap();
    for to in [TokenUse::Clone, TokenUse::Repository, TokenUse::Agent] {
        let token = login.token("acme", "widgets", to).await.unwrap();
        assert_eq!(token, "ghs_installation");
    }
    let minted = minted.lock().unwrap();
    assert_eq!(minted.len(), 3);
    assert!(minted
        .iter()
        .all(|m| m["repositories"] == json!(["widgets"])));
    assert_eq!(
        minted[0]["permissions"],
        json!({"contents": "write", "metadata": "read"}),
        "a clone may push"
    );
    assert_eq!(minted[1].get("permissions"), None);
    let agent = minted[2]["permissions"].as_object().unwrap();
    assert!(agent.contains_key("pull_requests"));
    assert!(agent.values().all(|level| level == "read"), "{agent:?}");
    let _ = fs::remove_dir_all(directory);
}

#[tokio::test]
async fn the_login_grants_jobs_the_app_s_jwt_and_knows_its_bot() {
    let (engine, directory) = engine().await;
    store_app(&engine, KEY, Some("hulahoop")).await;
    let login = GithubKind.login(&engine).await.unwrap().unwrap();
    assert_eq!(login.job_grant().unwrap().split('.').count(), 3);
    assert_eq!(login.bot_login().as_deref(), Some("hulahoop[bot]"));

    store_app(&engine, KEY, None).await;
    let unnamed = GithubKind.login(&engine).await.unwrap().unwrap();
    assert_eq!(unnamed.bot_login(), None);
    let _ = fs::remove_dir_all(directory);
}

/// What the login says about writing issues when GitHub answers its question
/// about the installation with `status` and `answer`.
async fn asked_to_write(status: StatusCode, answer: Value) -> Result<bool> {
    let (mut engine, directory) = engine().await;
    let asked: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let record = asked.clone();
    let app = Router::new().fallback(move |uri: Uri, headers: HeaderMap| async move {
        let bearer = headers["authorization"].to_str().unwrap().to_string();
        record.lock().unwrap().push((uri.to_string(), bearer));
        (status, Json(answer))
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    engine.github_api = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    store_app(&engine, KEY, None).await;
    let login = GithubKind.login(&engine).await.unwrap().unwrap();
    let may = login.may_write_issues("acme", "widgets").await;
    let _ = fs::remove_dir_all(directory);

    let asked = asked.lock().unwrap();
    assert_eq!(
        asked.len(),
        1,
        "one question, and no token minted: {asked:?}"
    );
    let (path, bearer) = &asked[0];
    assert_eq!(path, "/repos/acme/widgets/installation");
    assert_eq!(bearer.split('.').count(), 3, "asked with the App's JWT");
    may
}

#[tokio::test]
async fn the_login_may_write_issues_when_the_installation_grants_it() {
    for (permissions, may) in [
        (json!({"issues": "write"}), true),
        (json!({"issues": "admin"}), true),
        (json!({"issues": "read", "contents": "write"}), false),
        (json!({"contents": "write"}), false),
    ] {
        let answer = json!({"id": 77, "permissions": permissions});
        let said = asked_to_write(StatusCode::OK, answer.clone()).await;
        assert_eq!(said.unwrap(), may, "{answer}");
    }
}

#[tokio::test]
async fn without_an_installation_the_login_may_not_write_issues() {
    let answer = json!({"message": "Not Found"});
    let said = asked_to_write(StatusCode::NOT_FOUND, answer).await;
    assert!(!said.unwrap());
}

#[tokio::test]
async fn a_github_that_cannot_say_who_may_write_issues_is_an_error() {
    let answer = json!({"message": "Server Error"});
    let said = asked_to_write(StatusCode::INTERNAL_SERVER_ERROR, answer).await;
    assert!(said.is_err(), "{said:?}");
}
