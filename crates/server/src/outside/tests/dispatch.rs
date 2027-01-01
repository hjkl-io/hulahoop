//! The server's own dispatch passes a task from outside by without a word.
//! Each test starts a task that is not from outside the same way, so the
//! silence cannot come from a dispatch that starts nothing at all.

use super::world::{world, World};
use hulahoop_core::IssueStatus;
use uuid::Uuid;

/// The Developer works Backlog and To do.
const BY_AGENT: &str = "# Workflows\n\nTurns: 6\n\n## Backlog\n\nUsers: @Developer\n\nNext: To do\n\n## To do\n\nUsers: @Developer\n\nNext: In progress\n\n## In progress\n\nUsers: human\n\nNext: In review\n\n## Blocked\n\nUsers: human\n\nNext: In progress\n\n## In review\n\nUsers: human\n\nNext: Done\n\n## Done\n\nUsers: human\n\nNext: none\n";

async fn agents_world(tag: &str) -> World {
    let w = world(tag).await;
    w.engine.set_workflow(w.workspace, BY_AGENT).await.unwrap();
    w
}

async fn assert_untouched(w: &World, issue: Uuid, status: &str) {
    assert_eq!(w.runs(issue).await, 0, "no run in {status}");
    assert_eq!(w.comments(issue).await, 0, "no comment in {status}");
    assert_eq!(w.status(issue).await, status);
    assert!(w.awaits(issue).await, "nobody accepted it");
}

async fn dispatch(w: &World, issue: Uuid) {
    let task = w.stored(issue).await;
    w.engine.dispatch_if_agent_owns(&task).await.unwrap();
}

#[tokio::test]
async fn dispatch_skips_it_in_silence() {
    let w = agents_world("dispatch").await;
    let (waiting, plain) = (w.outside(1).await, w.plain(2).await);
    dispatch(&w, plain).await;
    assert_eq!(w.runs(plain).await, 1, "an agent works Backlog here");
    dispatch(&w, waiting).await;
    assert_untouched(&w, waiting, "backlog").await;
}

#[tokio::test]
async fn dispatch_skips_it_before_the_turn_cap() {
    let w = agents_world("dispatch-cap").await;
    let waiting = w.outside(1).await;
    sqlx::query("update issues set turns_used = 6 where id = ?")
        .bind(waiting)
        .execute(&w.engine.db.pool)
        .await
        .unwrap();
    dispatch(&w, waiting).await;
    assert_untouched(&w, waiting, "backlog").await;
}

/// The sweep after a probe does not look at Backlog. The task stored in To do
/// shows that it would be passed by where the sweep does look.
#[tokio::test]
async fn the_sweep_after_a_probe_skips_it_in_silence() {
    let w = agents_world("owed").await;
    let (backlog, todo, plain) = (w.outside(1).await, w.outside(2).await, w.plain(3).await);
    w.put_in(todo, IssueStatus::Todo).await;
    w.put_in(plain, IssueStatus::Todo).await;
    w.engine
        .retry_owed_turns(w.repo, w.developer)
        .await
        .unwrap();
    assert_eq!(w.runs(plain).await, 1, "the sweep starts what it owes");
    assert_untouched(&w, backlog, "backlog").await;
    assert_untouched(&w, todo, "todo").await;
}
