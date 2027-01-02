//! The text of a published issue: it follows its task, and nothing written on
//! the hub comes back into the task but comments and the issue's state.

use super::world::{issue_text, noted, two_way_world, SyncWorld, STRANGER};
use crate::db::now_rfc3339;
use crate::services::issues::TextField;
use crate::services::repos::NewRepo;
use crate::services::{IssueService, RepoService};
use uuid::Uuid;

/// A published task and the number of its issue.
async fn published(w: &SyncWorld) -> (Uuid, i64) {
    let task = w.planned_task("It wobbles", "Badly.").await.id;
    w.round().await;
    let link = w.link_of(task).await.expect("it was published");
    (task, link.number)
}

/// The issue holds the task's title and text as they are now.
async fn assert_follows(w: &SyncWorld, task: Uuid, number: i64) {
    let task = w.task(task).await;
    let issue = w.hub().issue(number);
    assert_eq!(issue.title, task.title);
    assert_eq!(issue.body, Some(issue_text(&task)));
}

#[tokio::test]
async fn an_edit_of_the_task_reaches_the_issue_once() {
    let w = two_way_world().await;
    let (task, number) = published(&w).await;
    for (field, text, sent) in [
        (TextField::Title, "It wobbles a lot", 1),
        (TextField::Body, "Very badly.", 2),
    ] {
        w.edit_task(task, field, text).await;
        assert_eq!(w.writes().len(), sent, "an edit itself sends nothing");
        w.round().await;
        assert_follows(&w, task, number).await;
        let link = w.link_of(task).await.unwrap();
        assert_eq!(link.hub_updated_at, w.hub().issue(number).updated_at);
        w.round().await;
        assert_eq!(w.writes().len(), sent + 1, "{text} is sent once");
    }
}

#[tokio::test]
async fn an_edit_on_the_hub_changes_nothing_until_the_task_is_edited() {
    let w = two_way_world().await;
    let (task, number) = published(&w).await;
    let seen = w.link_of(task).await.unwrap().text_seen;
    w.hub().edit_issue(number, "Scribbled", Some("Over it."));
    w.round().await;
    w.round().await;
    let kept = w.task(task).await;
    assert_eq!(
        (kept.title.as_str(), kept.body.as_str()),
        ("It wobbles", "Badly.")
    );
    assert_eq!(w.hub().issue(number).title, "Scribbled");
    assert_eq!(w.writes(), ["create_issue"]);
    let link = w.link_of(task).await.unwrap();
    assert_eq!(link.text_seen, seen);
    assert_eq!(link.hub_updated_at, w.hub().issue(number).updated_at);

    w.edit_task(task, TextField::Body, "Very badly.").await;
    w.round().await;
    assert_follows(&w, task, number).await;
}

#[tokio::test]
async fn a_finished_task_and_one_that_moved_away_keep_their_issue() {
    let w = two_way_world().await;
    let (task, number) = published(&w).await;
    let issues = IssueService::new(&w.base.engine.db);
    issues
        .set_status(task, "done", None, &now_rfc3339())
        .await
        .unwrap();
    w.edit_task(task, TextField::Title, "It wobbled").await;
    w.round().await;
    assert_follows(&w, task, number).await;

    let project = w.task(task).await.project_id.unwrap();
    let elsewhere = RepoService::new(&w.base.engine.db)
        .create(NewRepo {
            project_id: project,
            name: "gadgets",
            remote_url: "memory://acme/gadgets",
            vcs: "jj",
            base_bookmark: "main",
        })
        .await
        .unwrap();
    issues
        .move_to(task, Some(project), Some(elsewhere))
        .await
        .unwrap();
    w.edit_task(task, TextField::Title, "It wobbled once").await;
    w.round().await;
    assert_follows(&w, task, number).await;
    assert_eq!(w.hub().issue(number).state, "closed");
    // The close, once, and the two texts.
    let sent = [
        "create_issue",
        "change_issue",
        "change_issue",
        "change_issue",
    ];
    assert_eq!(w.writes(), sent);
}

#[tokio::test]
async fn a_published_issue_is_no_second_task_and_its_comments_come_in() {
    let w = two_way_world().await;
    let (task, number) = published(&w).await;
    w.round().await;
    w.hub().comment_on_issue(number, "Mine too.", STRANGER);
    w.round().await;
    w.round().await;
    assert_eq!(w.titles().await, ["It wobbles"]);
    assert_eq!(w.said(task).await, [("hub".into(), "Mine too.".into())]);
    assert_eq!(w.task(task).await.body, "Badly.");
}

#[tokio::test]
async fn a_close_and_a_reopen_are_still_noted() {
    let w = two_way_world().await;
    let (task, number) = published(&w).await;
    w.hub().close_issue(number);
    w.round().await;
    assert_eq!(w.link_of(task).await.unwrap().state, "closed");
    w.hub().reopen_issue(number);
    w.round().await;
    w.round().await;
    assert_eq!(w.link_of(task).await.unwrap().state, "open");
    let note = |change: &str| noted(&format!("Issue #{number} was {change} on GitHub."));
    assert_eq!(w.said(task).await, [note("closed"), note("reopened")]);
    assert_eq!(w.task(task).await.status, "backlog");
    assert_eq!(w.writes(), ["create_issue"]);
}
