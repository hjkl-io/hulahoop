//! What stops publishing: a login that may not write, a hub that refuses one
//! issue or all of them, and a read that failed before.

use super::world::{two_way_world, SyncWorld, STRANGER};
use crate::services::issues::TextField;
use serde_json::{json, Value};

pub(super) const MAY_NOT_WRITE: &str = "Hulahoop's GitHub App may not write issues in `widgets`: closing an issue and posting a comment will not work, and on Two-way nothing is published. Grant it Issues: Read and write.";

/// The repository's problem and the word for its kind, as the dialog reads them.
pub(super) async fn shown(w: &SyncWorld) -> (Value, Value) {
    let document = format!(
        r#"{{ projects(workspaceId: "{}") {{ repos {{ id issueSyncProblem issueSyncProblemKind }} }} }}"#,
        w.workspace
    );
    let answer = w.ask(document).await;
    let repo = &answer["projects"][0]["repos"][0];
    assert_eq!(repo["id"], json!(w.base.repo));
    (
        repo["issueSyncProblem"].clone(),
        repo["issueSyncProblemKind"].clone(),
    )
}

#[tokio::test]
async fn the_missing_write_permission_is_named_by_a_word() {
    let w = two_way_world().await;
    w.round().await;
    assert_eq!(shown(&w).await, (Value::Null, Value::Null));
    w.hub().deny_issue_writes();
    w.round().await;
    assert_eq!(
        shown(&w).await,
        (json!(MAY_NOT_WRITE), json!("issues_write"))
    );
}

#[tokio::test]
async fn a_write_refused_for_want_of_permission_has_the_same_word() {
    let w = two_way_world().await;
    w.planned_task("Ours", "").await;
    w.hub().refuse_issue_writes(Some(403));
    w.round().await;
    assert_eq!(
        shown(&w).await,
        (json!(MAY_NOT_WRITE), json!("issues_write"))
    );
}

#[tokio::test]
async fn any_other_problem_has_no_word() {
    let unread = two_way_world().await;
    unread.hub().refuse_issues(Some(403));
    let unpublished = two_way_world().await;
    unpublished.planned_task("Refused", "").await;
    unpublished.hub().refuse_issue_titled("Refused");
    for w in [unread, unpublished] {
        w.round().await;
        let (problem, kind) = shown(&w).await;
        assert!(problem.is_string(), "there is a problem to tell apart");
        assert_eq!(kind, Value::Null, "{problem}");
    }
}

#[tokio::test]
async fn a_login_that_may_not_write_sends_nothing_and_still_reads() {
    let w = two_way_world().await;
    w.round().await;
    assert_eq!(w.problem().await, None);
    w.hub().deny_issue_writes();
    w.round().await;
    assert_eq!(
        w.problem().await.as_deref(),
        Some(MAY_NOT_WRITE),
        "it is said before a task waits"
    );

    let task = w.planned_task("Ours", "").await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.round().await;
    assert_eq!(w.writes(), [""; 0]);
    assert_eq!(w.link_of(task.id).await, None);
    assert_eq!(w.problem().await.as_deref(), Some(MAY_NOT_WRITE));
    assert_eq!(w.titles().await, ["Ours", "It wobbles"]);
}

#[tokio::test]
async fn a_refused_write_is_worded_the_same_and_ends_the_pass() {
    for status in [401, 403] {
        let w = two_way_world().await;
        w.hub().file_milestone("Beta");
        w.planned_task("First", "").await;
        w.planned_task("Second", "").await;
        w.hub().refuse_issue_writes(Some(status));
        w.round().await;
        assert_eq!(w.writes(), ["create_issue"], "{status} ends the pass");
        assert_eq!(w.problem().await.as_deref(), Some(MAY_NOT_WRITE));

        w.hub().refuse_issue_writes(None);
        w.round().await;
        assert_eq!(w.problem().await, None);
        assert_eq!(w.writes(), ["create_issue"; 3], "nothing was lost");
    }
}

#[tokio::test]
async fn a_repository_the_hub_cannot_find_ends_the_pass_in_the_hubs_words() {
    let w = two_way_world().await;
    w.hub().file_milestone("Beta");
    let first = w.planned_task("First", "").await;
    w.planned_task("Second", "").await;
    w.hub().refuse_issue_writes(Some(404));
    w.round().await;
    assert_eq!(w.writes(), ["create_issue"]);
    assert_eq!(
        w.problem().await,
        Some(format!(
            "`{}` was not published: Memory refused create_issue (404): Forbidden",
            first.issue_key
        ))
    );
}

#[tokio::test]
async fn one_refused_task_does_not_stop_the_next() {
    let w = two_way_world().await;
    let refused = w.planned_task("Refused", "").await;
    let also = w.planned_task("Refused too", "").await;
    let accepted = w.planned_task("Accepted", "").await;
    w.hub().refuse_issue_titled("Refused");
    w.hub().refuse_issue_titled("Refused too");
    w.round().await;
    assert_eq!(w.writes(), ["create_issue"; 3]);
    assert_eq!(w.link_of(refused.id).await, None);
    assert_eq!(w.link_of(also.id).await, None);
    assert!(w.link_of(accepted.id).await.is_some());
    assert_eq!(
        w.problem().await,
        Some(format!(
            "`{}` was not published: Memory refused create_issue (422): Validation Failed",
            refused.issue_key
        )),
        "the first failure is the one shown"
    );
}

#[tokio::test]
async fn one_refused_edit_does_not_stop_the_next_and_is_tried_again() {
    let w = two_way_world().await;
    let first = w.planned_task("First", "").await;
    let second = w.planned_task("Second", "").await;
    w.round().await;
    w.hub().refuse_issue_titled("Refused");
    w.edit_task(first.id, TextField::Title, "Refused").await;
    w.edit_task(second.id, TextField::Title, "Accepted").await;
    w.round().await;
    let number = w.link_of(first.id).await.unwrap().number;
    let other = w.link_of(second.id).await.unwrap().number;
    assert_eq!(w.hub().issue(number).title, "First");
    assert_eq!(w.hub().issue(other).title, "Accepted");
    assert_eq!(
        w.problem().await,
        Some(format!(
            "`{}`'s issue #{number} was not updated: Memory refused change_issue (422): Validation Failed",
            first.issue_key
        ))
    );

    w.edit_task(first.id, TextField::Title, "Better").await;
    w.round().await;
    assert_eq!(w.hub().issue(number).title, "Better");
    assert_eq!(w.problem().await, None);
}

#[tokio::test]
async fn nothing_is_published_past_a_failed_read() {
    let w = two_way_world().await;
    w.planned_task("Ours", "").await;
    w.hub().refuse_issues(Some(403));
    w.round().await;
    assert_eq!(w.writes(), [""; 0]);
    assert_eq!(
        w.problem().await.as_deref(),
        Some("Hulahoop's GitHub App may not read issues in `widgets`. Grant it the Issues permission.")
    );
    w.hub().refuse_issues(None);
    w.round().await;
    assert_eq!(w.writes(), ["create_issue"]);
}
