//! Rows that tests in several modules start from, written as they are stored.

use crate::db::{now_rfc3339, Db};
use crate::services::hub_issue_comments::{HubIssueCommentService, NewCommentMap};
use crate::services::hub_issues::BY_HUB;
use uuid::Uuid;

/// A project of `workspace` and its one repository; answers the repository.
pub async fn repository(db: &Db, workspace: Uuid) -> Uuid {
    let (project, repo) = (Uuid::now_v7(), Uuid::now_v7());
    let now = now_rfc3339();
    sqlx::query(
        "insert into projects (id, workspace_id, name, created_at) values (?, ?, 'App', ?)",
    )
    .bind(project)
    .bind(workspace)
    .bind(&now)
    .execute(&db.pool)
    .await
    .unwrap();
    sqlx::query("insert into repos (id, project_id, name, remote_url, contract_version, created_at) values (?, ?, 'repo', '/srv/repo', '1', ?)")
        .bind(repo)
        .bind(project)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
    repo
}

/// The Backlog task `HUB-{number}` of `workspace`, working in `repo`.
pub async fn task(db: &Db, workspace: Uuid, repo: Uuid, number: i64) -> Uuid {
    let issue = Uuid::now_v7();
    let now = now_rfc3339();
    sqlx::query("insert into issues (id, workspace_id, project_id, repo_id, issue_key, number, title, body, status, created_at, updated_at) values (?, ?, (select project_id from repos where id = ?), ?, ?, ?, 'As filed', 'The text.', 'backlog', ?, ?)")
        .bind(issue)
        .bind(workspace)
        .bind(repo)
        .bind(repo)
        .bind(format!("HUB-{number}"))
        .bind(number)
        .bind(&now)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
    issue
}

/// A comment on `issue` by `author_type` and `author_id`; answers its id.
pub async fn comment(db: &Db, issue: Uuid, author_type: &str, author_id: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("insert into comments (id, issue_id, author_type, author_id, body, created_at) values (?, ?, ?, ?, 'Same here.', ?)")
        .bind(id)
        .bind(issue)
        .bind(author_type)
        .bind(author_id)
        .bind(now_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
    id
}

/// Ties `issue` to the open hub issue `number` of `repo`, filed by `octocat`.
/// `created_by` is the side that made it, `hub` or `hulahoop`; `outside` says
/// it waits for a person to accept it.
pub async fn hub_link(
    db: &Db,
    issue: Uuid,
    repo: Uuid,
    number: i64,
    created_by: &str,
    outside: bool,
) {
    sqlx::query("insert into hub_issues (issue_id, repo_id, number, url, created_by, author_login, outside, state, text_seen, created_at) values (?, ?, ?, ?, ?, 'octocat', ?, 'open', 'seen', ?)")
        .bind(issue)
        .bind(repo)
        .bind(number)
        .bind(format!("https://github.com/acme/widgets/issues/{number}"))
        .bind(created_by)
        .bind(i64::from(outside))
        .bind(now_rfc3339())
        .execute(&db.pool)
        .await
        .expect("hub_issues holds the link");
}

/// A comment `login` wrote on the hub issue `issue` is, tied to its hub
/// comment in `repo`. `outside` says its author is not one of the
/// repository's own people. Answers the comment's id.
pub async fn hub_comment(db: &Db, issue: Uuid, repo: Uuid, login: &str, outside: bool) -> Uuid {
    let id = comment(db, issue, "hub", login).await;
    let map = NewCommentMap {
        comment_id: id,
        issue_id: issue,
        repo_id: repo,
        hub_ref: &format!("github-{id}"),
        created_by: BY_HUB,
        author_login: login,
        outside,
    };
    HubIssueCommentService::map_in(&db.orm, map).await.unwrap();
    id
}
