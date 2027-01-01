//! What a change of a linked issue on the hub does to its task: its text
//! follows, its state is noted, and its status never moves.

use super::world::{noted, sync_world, SyncWorld, STRANGER};
use crate::db::now_rfc3339;
use crate::hub::tests::memory::ME;
use crate::services::{IssueService, RunService};
use hulahoop_core::IssueStatus;
use std::slice;
use uuid::Uuid;

/// Issue #8, which came in with this text; answers its task.
async fn came_in(w: &SyncWorld, body: &str) -> Uuid {
    w.hub().file_issue(8, "It wobbles", Some(body), ME);
    w.round().await;
    w.link(8).await.issue_id
}

#[tokio::test]
async fn an_edit_on_the_hub_reaches_the_task() {
    let w = sync_world().await;
    let issue = came_in(&w, "Badly.").await;
    for (title, body) in [
        ("It wobbles a lot", Some("Badly.")),
        ("It wobbles a lot", Some("Very badly.")),
        ("It wobbles a lot", None),
    ] {
        w.hub().edit_issue(8, title, body);
        w.round().await;
        let task = w.task(issue).await;
        assert_eq!(task.title, title);
        assert_eq!(task.body, body.unwrap_or_default());
    }
    assert_eq!(w.said(issue).await, [], "an edit leaves no note");
}

#[tokio::test]
async fn a_tick_survives_until_the_hubs_text_changes() {
    let w = sync_world().await;
    let issue = came_in(&w, "- [ ] It works\n- [ ] Docs\n").await;
    let engine = &w.base.engine;
    let run = RunService::new(&engine.db)
        .newest_of_issue(w.base.issue)
        .await
        .unwrap()
        .expect("the world's own task has a run");
    let task = w.task(issue).await;
    engine
        .record_check(&run, &task, "task", 1, true)
        .await
        .unwrap();
    engine.apply_checks(&task, &run).await.unwrap();

    let ticked = "- [x] It works\n- [ ] Docs\n";
    w.round().await;
    assert_eq!(w.task(issue).await.body, ticked, "a quiet round");
    // Each of these changes the issue on the hub, but not its text.
    w.hub().comment_on_issue(8, "Mine too.", STRANGER);
    w.round().await;
    assert_eq!(w.task(issue).await.body, ticked, "a comment");
    w.hub().close_issue(8);
    w.round().await;
    assert_eq!(w.task(issue).await.body, ticked, "a close");

    w.hub().edit_issue(8, "It wobbles", Some("- [ ] Docs\n"));
    w.round().await;
    assert_eq!(w.task(issue).await.body, "- [ ] Docs\n");
}

#[tokio::test]
async fn a_close_and_a_reopen_are_noted_and_move_nothing() {
    let w = sync_world().await;
    let issue = came_in(&w, "Badly.").await;
    let closed = noted("Issue #8 was closed on GitHub.");
    let reopened = noted("Issue #8 was reopened on GitHub.");
    IssueService::new(&w.base.engine.db)
        .set_status(issue, IssueStatus::Todo.as_str(), None, &now_rfc3339())
        .await
        .unwrap();

    w.hub().close_issue(8);
    w.round().await;
    w.round().await;
    assert_eq!(w.said(issue).await, slice::from_ref(&closed));
    assert_eq!(w.task(issue).await.status, "todo");
    assert_eq!(w.link(8).await.state, "closed");

    w.hub().reopen_issue(8);
    w.round().await;
    w.round().await;
    assert_eq!(w.said(issue).await, [closed, reopened]);
    assert_eq!(w.task(issue).await.status, "todo");
    assert_eq!(w.link(8).await.state, "open");
}

#[tokio::test]
async fn a_close_undone_before_the_next_round_leaves_no_note() {
    let w = sync_world().await;
    let issue = came_in(&w, "Badly.").await;
    w.hub().close_issue(8);
    w.hub().reopen_issue(8);
    w.round().await;
    assert_eq!(w.said(issue).await, []);
}
