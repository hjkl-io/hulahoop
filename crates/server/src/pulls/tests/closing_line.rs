//! The line that has GitHub close a task's issue when its pull request is
//! merged, at the end of the pull request's description.

use crate::hub::tests::memory_world::{memory_world, MemoryWorld};
use crate::services::hub_issues::{NewLink, BY_HUB};
use crate::services::repos::NewRepo;
use crate::services::{HubIssueService, IssueService, RepoService};
use uuid::Uuid;

/// Most characters GitHub takes in a description.
const MOST: usize = 65_536;

/// The task's issue is #41 of `repo`.
async fn link(w: &MemoryWorld, repo: Uuid) {
    let link = NewLink {
        issue_id: w.issue,
        repo_id: repo,
        number: 41,
        url: "https://github.com/acme/widgets/issues/41",
        created_by: BY_HUB,
        author_login: "octocat",
        outside: false,
        state: "open",
        text_seen: "aa01",
        hub_updated_at: None,
        milestone_number: None,
    };
    HubIssueService::link_in(&w.engine.db.orm, link)
        .await
        .unwrap();
}

/// Another repository of the task's project, on GitHub.
async fn other_repo(w: &MemoryWorld, remote_url: &str) -> Uuid {
    RepoService::new(&w.engine.db)
        .create(NewRepo {
            project_id: w.task().await.project_id.unwrap(),
            name: "gadgets",
            remote_url,
            vcs: "jj",
            base_bookmark: "main",
        })
        .await
        .unwrap()
}

/// The agent gives the description.
async fn give(w: &MemoryWorld, description: &str) {
    IssueService::new(&w.engine.db)
        .set_pull_request_text(w.issue, None, Some(description))
        .await
        .unwrap();
}

async fn body(w: &MemoryWorld) -> String {
    let task = w.task().await;
    let (title, body) = w.engine.pull_request_text(&task, None).await.unwrap();
    assert_eq!(title, "Widen the widget", "the title never changes");
    body
}

/// `body` is `text`, a blank line and `line`.
fn assert_ends(body: &str, text: &str, line: &str) {
    let expected = format!("{}\n\n{line}", text.trim_end());
    assert_eq!(body.trim_end(), expected);
}

#[tokio::test]
async fn a_built_description_ends_with_the_line() {
    let w = memory_world().await;
    let plain = body(&w).await;
    assert!(!plain.contains("Fixes"), "no issue, no line: {plain}");
    link(&w, w.repo).await;
    assert_ends(&body(&w).await, &plain, "Fixes #41");
}

#[tokio::test]
async fn a_given_description_ends_with_the_line() {
    let w = memory_world().await;
    let given = "## Why\n\nIt also fixes #41 in part.\nFixes #410";
    give(&w, given).await;
    assert_eq!(body(&w).await, given, "without an issue it is used exactly");
    link(&w, w.repo).await;
    assert_ends(&body(&w).await, given, "Fixes #41");
}

#[tokio::test]
async fn a_description_that_has_the_line_is_left_alone() {
    let w = memory_world().await;
    link(&w, w.repo).await;
    for given in [
        "Wider.\n\nFixes #41",
        "Wider.\n\n  fixes #41  ",
        "FIXES #41\n\nWider.",
    ] {
        give(&w, given).await;
        assert_eq!(body(&w).await, given);
    }
    give(&w, "Wider.").await;
    assert_ends(&body(&w).await, "Wider.", "Fixes #41");
}

#[tokio::test]
async fn an_issue_of_another_repository_is_named_in_full() {
    let w = memory_world().await;
    give(&w, "Wider.").await;
    let other = other_repo(&w, "https://github.com/acme/gadgets").await;
    link(&w, other).await;
    assert_ends(&body(&w).await, "Wider.", "Fixes acme/gadgets#41");
}

#[tokio::test]
async fn an_issue_of_a_repository_without_a_full_name_gets_no_line() {
    let w = memory_world().await;
    give(&w, "Wider.").await;
    let other = other_repo(&w, "/srv/gadgets").await;
    link(&w, other).await;
    assert_eq!(body(&w).await, "Wider.");
    // The same issue of the task's own repository needs no name.
    sqlx::query("update hub_issues set repo_id = ?")
        .bind(w.repo)
        .execute(&w.engine.db.pool)
        .await
        .unwrap();
    assert_ends(&body(&w).await, "Wider.", "Fixes #41");
}

/// The limit counts characters, so the text here has more bytes than that.
#[tokio::test]
async fn a_description_at_the_limit_is_cut_so_that_the_line_fits() {
    let w = memory_world().await;
    let given = "é".repeat(MOST);
    give(&w, &given).await;
    assert_eq!(body(&w).await, given);
    link(&w, w.repo).await;
    let body = body(&w).await;
    let length = body.chars().count();
    assert!(body.trim_end().ends_with("é\n\nFixes #41"));
    assert!(length <= MOST, "{length}");
    assert!(length > MOST - 20, "no more is cut than needed: {length}");
}
