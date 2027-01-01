//! A parent from outside whose sub-tasks are ordinary tasks. They are worked
//! while it waits, and it takes the status they earned once it is accepted.

use super::world::{world, World};
use hulahoop_core::IssueStatus;
use uuid::Uuid;

/// `HUB-1` from outside over the ordinary `HUB-2` and `HUB-3`.
async fn waiting_family(w: &World) -> (Uuid, [Uuid; 2]) {
    let parent = w.outside(1).await;
    let subs = [w.plain(2).await, w.plain(3).await];
    w.family(parent, &subs).await;
    (parent, subs)
}

async fn move_each(w: &World, subs: &[Uuid], to: IssueStatus) {
    for sub in subs {
        w.engine.move_to(*sub, to).await.unwrap();
    }
}

#[tokio::test]
async fn it_stays_in_backlog_while_its_sub_tasks_are_worked() {
    let w = world("parent-waits").await;
    let (parent, subs) = waiting_family(&w).await;
    for status in [
        IssueStatus::Todo,
        IssueStatus::InProgress,
        IssueStatus::Blocked,
        IssueStatus::InReview,
    ] {
        move_each(&w, &subs, status).await;
        assert_eq!(w.status(parent).await, "backlog", "{status:?}");
    }
    assert!(w.awaits(parent).await, "its sub-tasks accept nothing");
}

/// Every server start derives all parents again.
#[tokio::test]
async fn finished_sub_tasks_leave_no_comment_and_no_merge_on_it() {
    let w = world("parent-done").await;
    let (parent, subs) = waiting_family(&w).await;
    move_each(&w, &subs, IssueStatus::Done).await;
    for _ in 0..2 {
        w.engine.follow_all_parents().await.unwrap();
    }
    let stored = w.stored(parent).await;
    assert_eq!(stored.status, "backlog");
    assert_eq!(stored.merged_at, None);
    assert_eq!(w.comments(parent).await, 0);
}

#[tokio::test]
async fn accepting_it_gives_it_the_status_its_sub_tasks_earned() {
    for (tag, moved, earned) in [
        ("none", None, "backlog"),
        ("todo", Some(IssueStatus::Todo), "todo"),
        ("progress", Some(IssueStatus::InProgress), "in_progress"),
        ("review", Some(IssueStatus::InReview), "in_review"),
    ] {
        let w = world(&format!("parent-earns-{tag}")).await;
        let (parent, subs) = waiting_family(&w).await;
        if let Some(status) = moved {
            move_each(&w, &subs, status).await;
        }
        w.engine.accept_outside(parent, w.user).await.unwrap();
        assert_eq!(w.status(parent).await, earned);
    }
}

#[tokio::test]
async fn accepting_it_after_the_last_sub_task_finishes_it_once() {
    let w = world("parent-finishes").await;
    let (parent, subs) = waiting_family(&w).await;
    move_each(&w, &subs, IssueStatus::Done).await;
    w.engine.accept_outside(parent, w.user).await.unwrap();
    w.engine.accept_outside(parent, w.user).await.unwrap();
    w.engine.follow_all_parents().await.unwrap();
    let stored = w.stored(parent).await;
    assert_eq!(stored.status, "done");
    assert!(stored.merged_at.is_some());
    assert_eq!(w.comments(parent).await, 1, "Done is said once");
}

/// Closed on purpose: accepting it does not open it, reopening it does.
#[tokio::test]
async fn a_cancelled_one_takes_the_earned_status_when_it_is_reopened() {
    let w = world("parent-cancelled").await;
    let (parent, subs) = waiting_family(&w).await;
    w.put_in(parent, IssueStatus::Cancelled).await;
    move_each(&w, &subs, IssueStatus::InProgress).await;
    w.engine.accept_outside(parent, w.user).await.unwrap();
    assert_eq!(w.status(parent).await, "cancelled");
    w.engine.reopen_as(parent, Some(w.user)).await.unwrap();
    assert_eq!(w.status(parent).await, "in_progress");
}
