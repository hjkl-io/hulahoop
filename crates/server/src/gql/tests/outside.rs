//! The mutations with which a person accepts a task from outside, one at a
//! time on a fresh task.

use crate::gql::testing::schema_as_owner;
use crate::outside::tests::world::{world, World};
use async_graphql::Response;
use hulahoop_core::IssueStatus;

async fn send(w: &World, mutation: String) -> Response {
    schema_as_owner(w.engine.clone())
        .await
        .execute(format!("mutation {{ {mutation} {{ id }} }}"))
        .await
}

async fn done(w: &World, mutation: String) {
    let response = send(w, mutation).await;
    assert!(response.errors.is_empty(), "{:?}", response.errors);
}

#[tokio::test]
async fn start_run_accepts_it() {
    let w = world("gql-start").await;
    let issue = w.outside(1).await;
    let agent = w.developer;
    done(
        &w,
        format!(r#"startRun(issueId: "{issue}", agentId: "{agent}")"#),
    )
    .await;
    assert_eq!(w.runs(issue).await, 1);
    w.assert_accepted(issue, 1, "startRun").await;
}

#[tokio::test]
async fn move_issue_out_of_backlog_accepts_it() {
    let w = world("gql-move").await;
    let issue = w.outside(1).await;
    done(
        &w,
        format!(r#"moveIssue(issueId: "{issue}", status: "todo")"#),
    )
    .await;
    assert_eq!(w.status(issue).await, "todo");
    w.assert_accepted(issue, 1, "moveIssue").await;
}

#[tokio::test]
async fn plan_issue_accepts_it() {
    let w = world("gql-plan").await;
    let issue = w.outside(1).await;
    done(
        &w,
        format!(r#"planIssue(issueId: "{issue}", planned: true)"#),
    )
    .await;
    assert_eq!(w.status(issue).await, "todo");
    w.assert_accepted(issue, 1, "planIssue").await;
}

#[tokio::test]
async fn reopen_issue_accepts_a_cancelled_one() {
    let w = world("gql-reopen").await;
    let issue = w.outside(1).await;
    w.put_in(issue, IssueStatus::Cancelled).await;
    done(&w, format!(r#"reopenIssue(issueId: "{issue}")"#)).await;
    assert_eq!(w.status(issue).await, "todo");
    w.assert_accepted(issue, 1, "reopenIssue").await;
}

/// On a parent it accepts the sub-tasks in Backlog and no other.
#[tokio::test]
async fn set_issue_milestone_accepts_it_and_its_backlog_sub_tasks() {
    let w = world("gql-milestone").await;
    let (alone, parent) = (w.outside(1).await, w.outside(2).await);
    let (backlog, cancelled) = (w.outside(3).await, w.outside(4).await);
    w.put_in(cancelled, IssueStatus::Cancelled).await;
    w.family(parent, &[backlog, cancelled]).await;
    let milestone = w.milestone().await;
    for issue in [alone, parent] {
        done(
            &w,
            format!(r#"setIssueMilestone(issueId: "{issue}", milestoneId: "{milestone}")"#),
        )
        .await;
    }
    for (number, issue) in [(1, alone), (2, parent), (3, backlog)] {
        w.assert_accepted(issue, number, "setIssueMilestone").await;
    }
    assert!(w.awaits(cancelled).await, "a cancelled sub-task waits on");
}

#[tokio::test]
async fn moving_its_parent_accepts_it() {
    let w = world("gql-parent").await;
    let moves = [
        r#"moveIssue(status: "todo", issueId: "#,
        r#"planIssue(planned: true, issueId: "#,
    ];
    for (number, mutation) in [(1, moves[0]), (4, moves[1])] {
        let parent = w.plain(number).await;
        let subs = [w.plain(number + 1).await, w.outside(number + 2).await];
        w.family(parent, &subs).await;
        done(&w, format!(r#"{mutation}"{parent}")"#)).await;
        assert_eq!(w.status(subs[1]).await, "todo", "{mutation}");
        w.assert_accepted(subs[1], number + 2, mutation).await;
    }
}

/// Nobody works Backlog here, so a start that names no agent is refused; the
/// person still said they want the task.
#[tokio::test]
async fn a_start_refused_for_another_reason_still_accepts_it() {
    let w = world("gql-refused").await;
    let issue = w.outside(1).await;
    let response = send(&w, format!(r#"startRun(issueId: "{issue}")"#)).await;
    let said = &response.errors.first().expect("nobody to run").message;
    assert!(said.contains("the workflow names nobody"), "{said}");
    assert_eq!(w.runs(issue).await, 0);
    w.assert_accepted(issue, 1, "a refused startRun").await;
}

#[tokio::test]
async fn cancelling_it_or_clearing_its_milestone_accepts_nothing() {
    let w = world("gql-no").await;
    let (cancelled, cleared) = (w.outside(1).await, w.outside(2).await);
    done(
        &w,
        format!(r#"abandonIssue(issueId: "{cancelled}", reason: "Not ours to do.")"#),
    )
    .await;
    assert_eq!(w.status(cancelled).await, "cancelled");
    done(&w, format!(r#"setIssueMilestone(issueId: "{cleared}")"#)).await;
    assert!(w.awaits(cancelled).await && w.awaits(cleared).await);
}

/// Nothing is left in Backlog to queue, so the move is refused; the person
/// still accepted the parent, and it shows what its sub-tasks earned.
#[tokio::test]
async fn a_parent_with_nothing_to_queue_is_accepted_by_a_refused_move() {
    let w = world("gql-parent-worked").await;
    let (parent, sub) = (w.outside(1).await, w.plain(2).await);
    w.family(parent, &[sub]).await;
    w.engine
        .move_to(sub, IssueStatus::InProgress)
        .await
        .unwrap();
    assert_eq!(w.status(parent).await, "backlog");
    let asked = format!(r#"moveIssue(issueId: "{parent}", status: "todo")"#);
    let response = send(&w, asked).await;
    let said = &response.errors.first().expect("nothing to queue").message;
    assert_eq!(said, "HUB-1 has no sub-task in Backlog to move to To do.");
    assert_eq!(w.status(parent).await, "in_progress");
    w.assert_accepted(parent, 1, "a refused moveIssue").await;
}
