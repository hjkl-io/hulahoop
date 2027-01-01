//! Whose login counts as somebody in the workspace.

use super::world::world;
use crate::db::{now_rfc3339, Db};
use crate::services::personal_tokens::{NewPersonalToken, PersonalTokenService};
use uuid::Uuid;

/// A person who stored a token of `login` on GitHub.
async fn person(db: &Db, login: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("insert into users (id, name, email, created_at) values (?, ?, ?, ?)")
        .bind(id)
        .bind(login)
        .bind(format!("{login}@example.test"))
        .bind(now_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
    store(db, id, "github", login).await;
    id
}

async fn store(db: &Db, user: Uuid, hub: &str, login: &str) {
    let token = NewPersonalToken {
        secret_ciphertext: "sealed",
        login,
        name: None,
        avatar_url: None,
        token_hint: "ghp_…abcd",
        problems: "[]",
        validated_at: "2026-12-01T10:00:00+00:00",
    };
    PersonalTokenService::new(db)
        .store(user, hub, token)
        .await
        .unwrap();
}

async fn join(db: &Db, workspace: Uuid, user: Uuid) {
    sqlx::query(
        "insert into workspace_members (workspace_id, user_id, role) values (?, ?, 'member')",
    )
    .bind(workspace)
    .bind(user)
    .execute(&db.pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn an_outsider_is_a_login_no_member_stored_for_that_hub() {
    let w = world("members").await;
    let db = &w.engine.db;
    let amy = person(db, "Amy-Dev").await;
    join(db, w.workspace, amy).await;
    store(db, amy, "gitlab", "amy-elsewhere").await;
    person(db, "stranger").await;
    let elsewhere = Uuid::now_v7();
    sqlx::query(
        "insert into workspaces (id, name, slug, default_prefix, created_at) values (?, 'Other', 'other', 'OTH', ?)",
    )
    .bind(elsewhere)
    .bind(now_rfc3339())
    .execute(&db.pool)
    .await
    .unwrap();
    let neighbour = person(db, "neighbour").await;
    join(db, elsewhere, neighbour).await;

    for (hub, login, outsider) in [
        ("github", "Amy-Dev", false),
        ("github", "amy-dev", false),
        ("github", "AMY-DEV", false),
        ("gitlab", "amy-elsewhere", false),
        ("github", "octocat", true),
        ("github", "amy-elsewhere", true),
        ("gitlab", "amy-dev", true),
        ("github", "stranger", true),
        ("github", "neighbour", true),
        ("github", "amy_dev", true),
        ("github", "%", true),
    ] {
        let answer = w.engine.outsider(w.workspace, hub, login).await.unwrap();
        assert_eq!(answer, outsider, "{login} on {hub}");
    }
    assert!(!w
        .engine
        .outsider(elsewhere, "github", "neighbour")
        .await
        .unwrap());
}
