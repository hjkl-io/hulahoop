//! What the engine refuses on a task from outside that nobody accepted,
//! whoever asks, and what it leaves alone.

use super::world::{reason, refusal, world};
use crate::waits::Asked;
use hulahoop_core::{IssueEvent, IssueStatus};

const EVERY_ASKED: [Asked; 4] = [Asked::Server, Asked::Person, Asked::PlanAgain, Asked::Again];

#[tokio::test]
async fn no_run_starts_whoever_asked() {
    let w = world("starts").await;
    for (number, asked) in (1..).zip(EVERY_ASKED) {
        let issue = w.outside(number).await;
        let said = refusal(w.start(issue, asked).await);
        assert_eq!(said, reason(number), "{asked:?}");
        assert_eq!(w.runs(issue).await, 0, "{asked:?}");
        assert!(w.awaits(issue).await, "{asked:?} accepts nothing");
    }
}

#[tokio::test]
async fn no_status_past_the_line_from_any_status() {
    let w = world("moves").await;
    let engine = &w.engine;
    let waiting = w.outside(1).await;
    let cancelled = w.outside(2).await;
    w.put_in(cancelled, IssueStatus::Cancelled).await;

    for target in [
        IssueStatus::Todo,
        IssueStatus::InProgress,
        IssueStatus::Blocked,
        IssueStatus::InReview,
        IssueStatus::Done,
    ] {
        let said = refusal(engine.move_to(waiting, target).await);
        assert_eq!(said, reason(1), "{target:?}");
        let said = refusal(engine.move_to(cancelled, target).await);
        assert_eq!(said, reason(2), "{target:?} from Cancelled");
    }
    let said = refusal(engine.transition(waiting, IssueEvent::Plan).await);
    assert_eq!(said, reason(1));
    let said = refusal(engine.transition(cancelled, IssueEvent::Reopen).await);
    assert_eq!(said, reason(2));
    assert_eq!(w.status(waiting).await, "backlog");
    assert_eq!(w.status(cancelled).await, "cancelled");
}

#[tokio::test]
async fn backlog_and_cancelled_stay_open_and_accept_nothing() {
    let w = world("line").await;
    let (moved, abandoned) = (w.outside(1).await, w.outside(2).await);
    w.engine
        .move_to(moved, IssueStatus::Cancelled)
        .await
        .unwrap();
    w.engine.move_to(moved, IssueStatus::Backlog).await.unwrap();
    assert_eq!(w.status(moved).await, "backlog");
    w.engine
        .transition(abandoned, IssueEvent::Abandon)
        .await
        .unwrap();
    assert_eq!(w.status(abandoned).await, "cancelled");
    assert!(w.awaits(moved).await && w.awaits(abandoned).await);
}

#[tokio::test]
async fn a_task_that_is_not_from_outside_starts_and_moves_as_before() {
    let w = world("inside").await;
    for (number, linked) in [(1, true), (3, false)] {
        let (started, moved) = (w.plain(number).await, w.plain(number + 1).await);
        if linked {
            w.link(started, number, false).await;
            w.link(moved, number + 1, false).await;
        }
        w.start(started, Asked::Server).await.unwrap();
        assert_eq!(w.runs(started).await, 1, "linked: {linked}");
        w.engine.transition(moved, IssueEvent::Plan).await.unwrap();
        assert_eq!(w.status(moved).await, "todo", "linked: {linked}");
        w.engine
            .move_to(moved, IssueStatus::InProgress)
            .await
            .unwrap();
        assert_eq!(w.status(moved).await, "in_progress", "linked: {linked}");
    }
}
