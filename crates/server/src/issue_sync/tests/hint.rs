//! Why a task is not an issue on its hub: one test for each row of the rule.
//! Every answer is read from GraphQL and from `read_task`, which must agree.

use super::world::{quiet_world, sync_world, two_way_world, SyncWorld, STRANGER};
use crate::issue_sync::IssueSync;
use crate::model::Issue;
use serde_json::Value;

/// The statements that finish the task `Ours`, each in one of the ways a task
/// can be finished.
const FINISHES: [&str; 3] = [
    "update issues set status = 'done' where title = 'Ours'",
    "update issues set status = 'cancelled' where title = 'Ours'",
    "update issues set merged_at = '2026-01-01T00:00:00Z' where title = 'Ours'",
];

/// A task of the world's project that has no repository.
async fn without_repository(w: &SyncWorld, planned: bool) -> Issue {
    let milestone = if planned {
        Some(w.milestone().await)
    } else {
        None
    };
    let task = w.write_task("Ours", "", milestone).await;
    w.execute("update issues set repo_id = null where title = 'Ours'")
        .await;
    let task = w.task(task.id).await;
    assert_eq!(task.repo_id, None);
    assert!(task.project_id.is_some());
    task
}

#[tokio::test]
async fn nothing_is_said_while_the_tasks_repository_is_off() {
    let mut w = quiet_world().await;
    // Its project's other repository does not speak for it.
    w.other_repo().await;
    let planned = w.planned_task("Ours", "").await;
    let unplanned = w.write_task("Another", "", None).await;
    assert_eq!(w.hint(&planned).await, Value::Null);
    assert_eq!(w.hint(&unplanned).await, Value::Null);
}

#[tokio::test]
async fn a_task_of_an_inbound_repository_is_inbound_only() {
    let w = sync_world().await;
    let planned = w.planned_task("Ours", "").await;
    let unplanned = w.write_task("Another", "", None).await;
    assert_eq!(w.hint(&planned).await, "inbound_only");
    assert_eq!(w.hint(&unplanned).await, "inbound_only");
}

#[tokio::test]
async fn a_two_way_task_without_a_milestone_is_told_so() {
    let w = two_way_world().await;
    let task = w.write_task("Ours", "", None).await;
    assert_eq!(w.hint(&task).await, "no_milestone");
    w.execute(FINISHES[0]).await;
    assert_eq!(
        w.hint(&task).await,
        "no_milestone",
        "the milestone is asked about before the end"
    );
}

#[tokio::test]
async fn nothing_is_said_of_a_finished_two_way_task() {
    for finish in FINISHES {
        let w = two_way_world().await;
        let task = w.planned_task("Ours", "").await;
        w.execute(finish).await;
        assert_eq!(w.hint(&task).await, Value::Null, "{finish}");
    }
}

#[tokio::test]
async fn a_planned_two_way_task_waits_for_the_next_sync() {
    let w = two_way_world().await;
    let task = w.planned_task("Ours", "").await;
    assert_eq!(w.hint(&task).await, "next_sync");
}

#[tokio::test]
async fn a_task_without_a_repository_needs_a_milestone_first() {
    let w = two_way_world().await;
    let task = without_repository(&w, false).await;
    assert_eq!(w.hint(&task).await, "no_milestone");
}

#[tokio::test]
async fn nothing_is_said_of_a_finished_task_without_a_repository() {
    for finish in FINISHES {
        let w = two_way_world().await;
        let task = without_repository(&w, true).await;
        w.execute(finish).await;
        assert_eq!(w.hint(&task).await, Value::Null, "{finish}");
    }
}

#[tokio::test]
async fn a_planned_task_without_a_repository_needs_one() {
    let w = two_way_world().await;
    let task = without_repository(&w, true).await;
    assert_eq!(w.hint(&task).await, "no_repository");
}

#[tokio::test]
async fn one_two_way_repository_decides_over_an_inbound_one() {
    let mut w = sync_world().await;
    w.other_repo().await;
    let task = without_repository(&w, true).await;
    assert_eq!(w.hint(&task).await, "no_repository");
}

#[tokio::test]
async fn a_task_without_a_repository_in_an_inbound_project_is_inbound_only() {
    let w = sync_world().await;
    let task = without_repository(&w, true).await;
    assert_eq!(w.hint(&task).await, "inbound_only");
}

#[tokio::test]
async fn nothing_is_said_when_no_repository_of_the_project_syncs() {
    let w = quiet_world().await;
    let task = without_repository(&w, true).await;
    assert_eq!(w.hint(&task).await, Value::Null);
}

#[tokio::test]
async fn nothing_is_said_of_a_task_without_a_project() {
    let w = two_way_world().await;
    without_repository(&w, true).await;
    w.execute("update issues set project_id = null where title = 'Ours'")
        .await;
    let tasks = w.tasks().await;
    assert_eq!((tasks.len(), tasks[0].project_id), (1, None));
    assert_eq!(w.hint(&tasks[0]).await, Value::Null);
}

#[tokio::test]
async fn nothing_is_said_of_a_task_that_is_an_issue() {
    let w = two_way_world().await;
    let published = w.planned_task("Ours", "").await;
    w.hub().file_issue(80, "It wobbles", None, STRANGER);
    w.round().await;
    let filed = w.task(w.link(80).await.issue_id).await;
    assert!(w.link_of(published.id).await.is_some());
    for mode in [IssueSync::TwoWay, IssueSync::Inbound] {
        w.set(mode).await;
        assert_eq!(w.hint(&published).await, Value::Null, "{mode:?}");
        assert_eq!(w.hint(&filed).await, Value::Null, "{mode:?}");
    }
}
