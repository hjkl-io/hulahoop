//! Which hub issues become tasks, and what such a task holds.

use super::world::{noted, quiet_world, sync_world, STRANGER};
use crate::hub::tests::memory::REPO_TOKEN;
use crate::issue_sync::IssueSync;

#[tokio::test]
async fn a_new_issue_becomes_one_backlog_task_with_its_link() {
    let w = sync_world().await;
    w.hub()
        .file_issue(8, "It wobbles", Some("Badly."), STRANGER);
    w.round().await;

    let tasks = w.tasks().await;
    assert_eq!(tasks.len(), 1);
    let task = &tasks[0];
    let own = w.base.task().await;
    assert_eq!(task.status, "backlog");
    assert_eq!(task.workspace_id, w.workspace);
    assert_eq!(task.project_id, own.project_id);
    assert_eq!(task.repo_id, Some(w.base.repo));
    assert_eq!(task.title, "It wobbles");
    assert_eq!(task.body, "Badly.");
    assert_eq!(task.priority, own.priority, "what a task has by default");
    assert_eq!(task.milestone_id, None);
    assert_eq!((own.issue_key.as_str(), own.number), ("WID-1", 1));
    assert_eq!((task.issue_key.as_str(), task.number), ("WID-2", 2));

    let link = w.link(8).await;
    assert_eq!(link.issue_id, task.id);
    assert_eq!(link.repo_id, w.base.repo);
    assert_eq!(link.url, "memory://acme/widgets/issues/8");
    assert_eq!(link.author_login, STRANGER);
    assert_eq!(link.created_by, "hub");
    assert_eq!(link.state, "open");
    assert_eq!(w.said(task.id).await, [], "an open issue needs no note");
    assert_eq!(w.runs(task.id).await, 0);
}

#[tokio::test]
async fn a_second_round_files_nothing_again() {
    let w = sync_world().await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.hub().comment_on_issue(8, "Mine too.", STRANGER);
    w.hub().file_issue(9, "It squeaks", None, STRANGER);
    w.round().await;
    w.round().await;

    assert_eq!(w.titles().await, ["It wobbles", "It squeaks"]);
    let task = w.task(w.link(8).await.issue_id).await;
    assert_eq!(task.body, "", "an issue without text");
    assert_eq!(w.comments(task.id).await.len(), 1);

    w.hub().comment_on_issue(8, "Still.", STRANGER);
    w.round().await;
    assert_eq!(w.tasks().await.len(), 2, "a changed issue is the same task");
}

#[tokio::test]
async fn an_issue_filed_before_the_sync_began_stays_out() {
    let w = quiet_world().await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.set(IssueSync::Inbound).await;
    w.hub().file_issue(9, "It squeaks", None, STRANGER);
    w.round().await;
    assert_eq!(w.titles().await, ["It squeaks"]);

    w.hub().edit_issue(8, "It wobbles a lot", None);
    w.round().await;
    assert_eq!(w.titles().await, ["It squeaks"], "a change is no filing");
    assert_eq!(w.find_link(8).await, None);
}

#[tokio::test]
async fn a_pull_request_becomes_no_task() {
    let w = sync_world().await;
    w.hub().open(7, "f00d", STRANGER);
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.round().await;
    assert_eq!(w.titles().await, ["It wobbles"]);
    assert_eq!(w.find_link(7).await, None);
}

#[tokio::test]
async fn an_issue_already_closed_comes_in_with_the_closed_note() {
    let w = sync_world().await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.hub().close_issue(8);
    w.round().await;
    w.round().await;

    let link = w.link(8).await;
    assert_eq!(link.state, "closed");
    assert_eq!(w.task(link.issue_id).await.status, "backlog");
    assert_eq!(
        w.said(link.issue_id).await,
        [noted("Issue #8 was closed on GitHub.")]
    );
}

#[tokio::test]
async fn the_hub_is_read_with_hulahoops_own_login() {
    let w = sync_world().await;
    let before = w.hub().tokens().len();
    w.round().await;
    let tokens = w.hub().tokens().split_off(before);
    assert!(!tokens.is_empty(), "a round opens a client");
    assert!(tokens.iter().all(|token| token == REPO_TOKEN), "{tokens:?}");
}

/// The task and its link are one write, and the round stops before the issue
/// that failed, so nothing is lost and nothing comes in twice.
#[tokio::test]
async fn an_issue_that_cannot_be_stored_is_tried_again() {
    let w = sync_world().await;
    w.execute("create trigger full before insert on hub_issues when new.number = 9 begin select raise(abort, 'no room'); end").await;
    for (number, title) in [(8, "First"), (9, "Second"), (10, "Third")] {
        w.hub().file_issue(number, title, None, STRANGER);
    }
    w.hub().comment_on_issue(10, "Mine too.", STRANGER);
    w.round().await;
    assert_eq!(w.titles().await, ["First"], "no task without its link");
    let problem = w.problem().await.expect("the failure is shown");
    assert!(problem.contains("no room"), "{problem}");

    w.execute("drop trigger full").await;
    w.round().await;
    assert_eq!(w.titles().await, ["First", "Second", "Third"]);
    assert_eq!(w.problem().await, None);
    let third = w.link(10).await.issue_id;
    assert_eq!(w.comments(third).await.len(), 1, "its comment waited too");
}
