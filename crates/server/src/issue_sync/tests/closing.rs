//! Closing the issue of a finished or abandoned task: when a round sends it,
//! with which reason, and that it is sent once per finish.

use super::publish_problems::{shown, MAY_NOT_WRITE};
use super::world::{sync_world, two_way_world, SyncWorld, STRANGER};
use crate::db::now_rfc3339;
use crate::hub::tests::memory::ME;
use crate::hub::{CloseAs, HubIssue};
use crate::issue_sync::IssueSync;
use crate::services::IssueService;
use futures::FutureExt;
use hulahoop_core::IssueStatus;
use serde_json::{json, Value};
use uuid::Uuid;

const REASON: &str = "Duplicate of #45.";

impl SyncWorld {
    /// An issue somebody filed on the hub that came in; answers its task.
    pub(super) async fn came_in(&self, number: i64, title: &str, author: &str) -> Uuid {
        self.hub().file_issue(number, title, Some("Badly."), author);
        self.round().await;
        self.link(number).await.issue_id
    }

    /// A planned task that was published; answers it and its issue's number.
    async fn published(&self, title: &str) -> (Uuid, i64) {
        let task = self.planned_task(title, "").await.id;
        self.round().await;
        let link = self.link_of(task).await.expect("it was published");
        (task, link.number)
    }

    pub(super) async fn abandon(&self, task: Uuid) {
        let user = self.user().await;
        let engine = &self.base.engine;
        engine
            .abandon_issue_as(task, REASON, Some(user))
            .await
            .unwrap();
        assert_eq!(self.task(task).await.status, "cancelled");
    }

    async fn move_task(&self, task: Uuid, target: IssueStatus) {
        self.base.engine.move_to(task, target).await.unwrap();
    }

    /// When the close of the task's issue was sent or found done.
    async fn close_sent_at(&self, task: Uuid) -> Option<String> {
        sqlx::query_scalar("select close_sent_at from hub_issues where issue_id = ?")
            .bind(task)
            .fetch_one(&self.base.engine.db.pool)
            .await
            .unwrap()
    }

    /// Whether the poll was asked for a round since this was last called.
    fn woken(&self) -> bool {
        let wake = &self.base.engine.issue_sync.wake;
        wake.notified().now_or_never().is_some()
    }

    fn times_asked_whether_it_may_write(&self) -> usize {
        let calls = self.hub().calls();
        let asks = calls.iter().filter(|call| **call == "may_write_issues");
        asks.count()
    }
}

#[tokio::test]
async fn an_abandoned_task_closes_the_issue_it_came_from_as_not_planned() {
    let w = sync_world().await;
    let task = w.came_in(8, "It wobbles", STRANGER).await;
    let before = w.hub().issue(8);
    w.abandon(task).await;
    assert_eq!(w.writes(), [""; 0], "the round sends it");
    w.round().await;

    let closed = w.hub().issue(8);
    assert_eq!(w.hub().closed_as(8), Some(CloseAs::NotPlanned));
    assert_eq!(w.writes(), ["change_issue"]);
    let expected = HubIssue {
        state: "closed".into(),
        updated_at: closed.updated_at.clone(),
        ..before
    };
    assert_eq!(closed, expected, "the reason stays in Hulahoop");
    let link = w.link(8).await;
    assert_eq!(link.state, "closed");
    assert_eq!(link.hub_updated_at, closed.updated_at);
    let sent = w.close_sent_at(task).await;
    assert!(sent.is_some());

    w.round().await;
    assert_eq!(w.writes(), ["change_issue"]);
    assert_eq!(w.link(8).await, link);
    assert_eq!(w.close_sent_at(task).await, sent);
    let abandoned = ("human".to_string(), format!("Abandoned: {REASON}"));
    assert_eq!(
        w.said(task).await,
        [abandoned],
        "its own close is no news from GitHub"
    );
    assert_eq!(w.problem().await, None);
}

#[tokio::test]
async fn an_abandoned_task_closes_the_issue_it_was_published_as() {
    let w = two_way_world().await;
    let (task, number) = w.published("Ours").await;
    w.abandon(task).await;
    w.round().await;
    w.round().await;
    assert_eq!(w.hub().issue(number).state, "closed");
    assert_eq!(w.hub().closed_as(number), Some(CloseAs::NotPlanned));
    assert_eq!(w.writes(), ["create_issue", "change_issue"]);
    assert_eq!(w.said(task).await.len(), 1, "only why it was abandoned");
}

#[tokio::test]
async fn nothing_is_closed_while_the_sync_is_off() {
    let w = two_way_world().await;
    let (task, number) = w.published("Ours").await;
    w.set(IssueSync::Off).await;
    w.abandon(task).await;
    w.round().await;
    assert_eq!(w.writes(), ["create_issue"]);
    assert_eq!(w.hub().issue(number).state, "open");

    w.set(IssueSync::Inbound).await;
    w.round().await;
    assert_eq!(w.hub().issue(number).state, "closed", "it waited");
}

#[tokio::test]
async fn a_task_moved_to_done_closes_its_issue_as_completed() {
    let w = two_way_world().await;
    let (task, number) = w.published("Ours").await;
    w.move_task(task, IssueStatus::Done).await;
    w.round().await;
    assert_eq!(w.hub().issue(number).state, "closed");
    assert_eq!(w.hub().closed_as(number), Some(CloseAs::Completed));
}

/// As when the pull request went into a branch that is not the default one.
#[tokio::test]
async fn a_merged_task_closes_its_issue_as_completed_whatever_its_status() {
    let w = two_way_world().await;
    let (task, number) = w.published("Ours").await;
    let issues = IssueService::new(&w.base.engine.db);
    let now = now_rfc3339();
    issues.finish(task, None, &now).await.unwrap();
    issues.set_status(task, "todo", None, &now).await.unwrap();
    assert!(w.task(task).await.merged_at.is_some());
    w.round().await;
    assert_eq!(w.hub().closed_as(number), Some(CloseAs::Completed));
}

#[tokio::test]
async fn an_unfinished_task_keeps_its_issue_open() {
    let w = sync_world().await;
    let task = w.came_in(8, "It wobbles", ME).await;
    let other = w.came_in(9, "It squeaks", ME).await;
    for status in [
        IssueStatus::Todo,
        IssueStatus::Blocked,
        IssueStatus::Backlog,
    ] {
        w.move_task(task, status).await;
        w.round().await;
        assert_eq!(w.hub().issue(8).state, "open", "{status:?}");
    }
    // So that the silence above is the task's and not the round's.
    w.move_task(other, IssueStatus::Done).await;
    w.round().await;
    assert_eq!(w.writes(), ["change_issue"]);
    assert_eq!(w.hub().issue(9).state, "closed");
}

#[tokio::test]
async fn an_issue_closed_on_the_hub_already_is_not_closed_again() {
    let w = sync_world().await;
    let task = w.came_in(8, "It wobbles", STRANGER).await;
    w.abandon(task).await;
    w.hub().close_issue(8);
    w.round().await;
    assert_eq!(w.writes(), [""; 0]);
    assert!(w.close_sent_at(task).await.is_some());

    w.hub().reopen_issue(8);
    w.round().await;
    w.round().await;
    assert_eq!(w.writes(), [""; 0], "this finish had its close");
    assert_eq!(w.hub().issue(8).state, "open");
}

#[tokio::test]
async fn an_issue_somebody_reopened_on_the_hub_stays_open() {
    let w = sync_world().await;
    let task = w.came_in(8, "It wobbles", STRANGER).await;
    w.abandon(task).await;
    w.round().await;
    assert_eq!(w.hub().issue(8).state, "closed");
    w.hub().reopen_issue(8);
    w.round().await;
    w.round().await;
    assert_eq!(w.hub().issue(8).state, "open");
    assert_eq!(w.link(8).await.state, "open");
    assert_eq!(w.writes(), ["change_issue"]);
}

#[tokio::test]
async fn a_task_reopened_and_abandoned_again_closes_its_issue_again() {
    let w = sync_world().await;
    let task = w.came_in(8, "It wobbles", STRANGER).await;
    w.abandon(task).await;
    w.round().await;
    assert!(w.close_sent_at(task).await.is_some());

    w.move_task(task, IssueStatus::Backlog).await;
    w.round().await;
    assert_eq!(w.close_sent_at(task).await, None);
    assert_eq!(w.hub().issue(8).state, "closed", "it is not reopened");
    assert_eq!(w.writes(), ["change_issue"]);

    w.hub().reopen_issue(8);
    w.round().await;
    w.abandon(task).await;
    w.round().await;
    assert_eq!(w.hub().issue(8).state, "closed");
    assert_eq!(w.writes(), ["change_issue"; 2]);
}

#[tokio::test]
async fn an_inbound_login_that_may_not_write_closes_nothing_and_says_so() {
    let w = sync_world().await;
    let task = w.came_in(8, "It wobbles", STRANGER).await;
    w.hub().deny_issue_writes();
    w.round().await;
    let denied = (json!(MAY_NOT_WRITE), json!("issues_write"));
    assert_eq!(shown(&w).await, denied, "before anybody abandons anything");

    w.abandon(task).await;
    w.round().await;
    assert_eq!(shown(&w).await, denied);
    assert_eq!(w.writes(), [""; 0]);
    assert_eq!(w.hub().issue(8).state, "open");

    w.hub().allow_issue_writes();
    w.round().await;
    assert_eq!(shown(&w).await, (Value::Null, Value::Null));
    assert_eq!(w.hub().issue(8).state, "closed");
}

#[tokio::test]
async fn a_round_asks_once_whether_it_may_write() {
    for mode in [IssueSync::Inbound, IssueSync::TwoWay] {
        let w = sync_world().await;
        w.set(mode).await;
        for rounds in 1..=2 {
            w.round().await;
            assert_eq!(w.times_asked_whether_it_may_write(), rounds, "{mode:?}");
        }
    }
}

#[tokio::test]
async fn a_close_refused_for_want_of_permission_ends_the_round() {
    for status in [401, 403] {
        let w = two_way_world().await;
        let first = w.came_in(8, "It wobbles", STRANGER).await;
        let second = w.came_in(9, "It squeaks", STRANGER).await;
        w.abandon(first).await;
        w.abandon(second).await;
        w.hub().file_milestone("Beta");
        w.planned_task("Ours", "").await;
        w.hub().refuse_issue_writes(Some(status));
        w.round().await;
        assert_eq!(w.writes(), ["change_issue"], "{status}");
        assert_eq!(
            shown(&w).await,
            (json!(MAY_NOT_WRITE), json!("issues_write"))
        );
        assert_eq!(w.close_sent_at(first).await, None, "it was not sent");

        w.hub().refuse_issue_writes(None);
        w.round().await;
        assert_eq!(w.hub().issue(8).state, "closed");
        assert_eq!(w.hub().issue(9).state, "closed");
        assert_eq!(w.problem().await, None);
    }
}

#[tokio::test]
async fn one_refused_close_stops_neither_the_next_nor_the_publishing() {
    let w = two_way_world().await;
    let gone = w.came_in(8, "It wobbles", STRANGER).await;
    let other = w.came_in(9, "It squeaks", STRANGER).await;
    w.abandon(gone).await;
    w.abandon(other).await;
    w.hub().delete_issue(8);
    let waiting = w.planned_task("Ours", "").await;
    w.round().await;

    assert_eq!(w.hub().closed_as(9), Some(CloseAs::NotPlanned));
    assert!(w.link_of(waiting.id).await.is_some(), "it was published");
    assert_eq!(
        w.writes(),
        ["change_issue", "change_issue", "create_issue"],
        "closing comes before publishing"
    );
    let key = w.task(gone).await.issue_key;
    assert_eq!(
        w.problem().await,
        Some(format!(
            "`{key}`'s issue #8 was not closed: Memory refused change_issue (404): Not Found"
        ))
    );
    assert_eq!(w.close_sent_at(gone).await, None, "it is tried again");
}

#[tokio::test]
async fn finishing_a_task_with_an_issue_wakes_the_poll() {
    let w = sync_world().await;
    let done = w.came_in(8, "It wobbles", ME).await;
    let cancelled = w.came_in(9, "It squeaks", ME).await;
    let plain = w.write_task("No issue", "", None).await.id;
    // Choosing Inbound wakes it too.
    w.woken();

    w.move_task(plain, IssueStatus::Done).await;
    assert!(!w.woken(), "a task without an issue has none to close");
    w.move_task(done, IssueStatus::Todo).await;
    assert!(!w.woken(), "it is not finished");
    w.move_task(done, IssueStatus::Done).await;
    assert!(w.woken(), "Done");
    w.move_task(cancelled, IssueStatus::Cancelled).await;
    assert!(w.woken(), "Cancelled");
}
