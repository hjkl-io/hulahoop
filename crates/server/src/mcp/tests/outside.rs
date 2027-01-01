//! The person tools on a task from outside: Lumi and a routine are refused
//! with the reason, and the same call by a person accepts the task.

use crate::mcp::lumi_caller::{LumiAsk, Origin};
use crate::mcp::tools::{self, Kind};
use crate::mcp::{run_call, Caller, Touched};
use crate::outside::tests::world::{reason, refusal, world, World};
use anyhow::Result;
use serde_json::{json, Value};
use uuid::Uuid;

async fn call(w: &World, caller: Caller, tool: &str, arguments: Value) -> Result<Value> {
    let found =
        tools::find(Kind::Person, tool, false).unwrap_or_else(|| panic!("{tool} is a person tool"));
    let args = tools::validate(found, Some(&arguments)).unwrap();
    run_call(&w.engine, &caller, tool, &args, &mut Touched::default()).await
}

/// Lumi calls, asked by the workspace's owner or by a routine.
async fn lumi(w: &World, origin: Origin, tool: &str, arguments: Value) -> Result<Value> {
    let ask = LumiAsk {
        job: Uuid::now_v7(),
        workspace: w.workspace,
        origin,
    };
    call(w, Caller::Lumi { user: w.user, ask }, tool, arguments).await
}

/// The workspace's owner calls with their own token.
async fn person(w: &World, tool: &str, arguments: Value) -> Result<Value> {
    call(w, Caller::Person { user: w.user }, tool, arguments).await
}

fn to(issue: Uuid, status: &str) -> Value {
    json!({ "task": issue.to_string(), "status": status })
}

/// What `abandon_task` takes: the tool that cancels, since `move_task` names
/// no Cancelled.
fn dropped(issue: Uuid) -> Value {
    json!({ "task": issue.to_string(), "reason": "Not ours to do." })
}

#[tokio::test]
async fn lumi_and_a_routine_cannot_move_it_to_to_do() {
    let w = world("mcp-move").await;
    for (number, origin) in [(1, Origin::Conversation), (2, Origin::Routine)] {
        let issue = w.outside(number).await;
        let said = refusal(lumi(&w, origin, "move_task", to(issue, "todo")).await);
        assert_eq!(said, reason(number), "{origin:?}");
        assert_eq!(w.status(issue).await, "backlog", "{origin:?}");
        assert_eq!(w.runs(issue).await, 0, "{origin:?}");
        assert!(w.awaits(issue).await, "{origin:?}");
    }
}

#[tokio::test]
async fn lumi_cannot_retry_its_run() {
    let w = world("mcp-retry").await;
    let issue = w.outside_with_failed_run(1).await;
    let asked = json!({ "task": issue.to_string() });
    let said = refusal(lumi(&w, Origin::Conversation, "retry_run", asked).await);
    assert_eq!(said, reason(1));
    assert_eq!(w.status(issue).await, "backlog");
    assert_eq!(w.runs(issue).await, 1, "only the run that failed");
    assert!(w.awaits(issue).await);
}

#[tokio::test]
async fn lumi_cancels_it_and_cannot_bring_it_back_to_to_do() {
    let w = world("mcp-cancel").await;
    let issue = w.outside(1).await;
    lumi(&w, Origin::Conversation, "abandon_task", dropped(issue))
        .await
        .expect("Lumi may cancel it");
    assert_eq!(w.status(issue).await, "cancelled");
    let said = refusal(lumi(&w, Origin::Conversation, "move_task", to(issue, "todo")).await);
    assert_eq!(said, reason(1));
    assert_eq!(w.status(issue).await, "cancelled");
    assert!(w.awaits(issue).await);
}

#[tokio::test]
async fn lumi_moving_a_parent_is_refused_before_any_sub_task_moves() {
    let w = world("mcp-parent").await;
    let parent = w.plain(1).await;
    let subs = [
        w.plain(2).await,
        w.outside(3).await,
        w.outside(4).await,
        w.plain(5).await,
    ];
    w.family(parent, &subs).await;
    let said = refusal(lumi(&w, Origin::Conversation, "move_task", to(parent, "todo")).await);
    assert_eq!(said, reason(3), "the first one nobody accepted is named");
    for sub in subs {
        assert_eq!(w.status(sub).await, "backlog");
    }
    assert!(w.awaits(subs[1]).await && w.awaits(subs[2]).await);
}

/// The parent itself waits for a person, and none of its sub-tasks does.
#[tokio::test]
async fn lumi_cannot_move_a_parent_from_outside_or_its_sub_tasks() {
    let w = world("mcp-outside-parent").await;
    let parent = w.outside(1).await;
    let subs = [w.plain(2).await, w.plain(3).await];
    w.family(parent, &subs).await;
    let said = refusal(lumi(&w, Origin::Conversation, "move_task", to(parent, "todo")).await);
    assert_eq!(said, reason(1));
    for issue in [parent, subs[0], subs[1]] {
        assert_eq!(w.status(issue).await, "backlog");
    }
    assert!(w.awaits(parent).await);
}

/// Lumi may work the ordinary sub-tasks; the parent waits for the person.
#[tokio::test]
async fn lumi_moving_a_sub_task_leaves_its_parent_in_backlog_until_accepted() {
    let w = world("mcp-sub-task").await;
    let parent = w.outside(1).await;
    let subs = [w.plain(2).await, w.plain(3).await];
    w.family(parent, &subs).await;
    for status in ["todo", "in_progress"] {
        lumi(&w, Origin::Conversation, "move_task", to(subs[0], status))
            .await
            .unwrap();
        assert_eq!(w.status(subs[0]).await, status);
        assert_eq!(w.status(parent).await, "backlog", "{status}");
    }
    assert!(w.awaits(parent).await);

    let milestone = w.milestone().await;
    let asked = json!({ "task": parent.to_string(), "milestone": milestone.to_string() });
    person(&w, "set_milestone", asked).await.unwrap();
    assert_eq!(w.status(parent).await, "in_progress");
    w.assert_accepted(parent, 1, "set_milestone").await;
}

#[tokio::test]
async fn lumi_gives_it_a_milestone_and_nobody_has_accepted_it() {
    let w = world("mcp-milestone").await;
    let milestone = w.milestone().await;
    for (number, origin) in [(1, Origin::Conversation), (2, Origin::Routine)] {
        let issue = w.outside(number).await;
        let asked = json!({ "task": issue.to_string(), "milestone": milestone.to_string() });
        lumi(&w, origin, "set_milestone", asked)
            .await
            .unwrap_or_else(|error| panic!("{origin:?}: {error:#}"));
        assert_eq!(w.stored(issue).await.milestone_id, Some(milestone));
        assert!(w.awaits(issue).await, "{origin:?} accepts nothing");
    }
}

#[tokio::test]
async fn a_person_moving_it_accepts_it() {
    let w = world("mcp-person-move").await;
    let issue = w.outside(1).await;
    person(&w, "move_task", to(issue, "todo")).await.unwrap();
    assert_eq!(w.status(issue).await, "todo");
    w.assert_accepted(issue, 1, "move_task").await;
}

#[tokio::test]
async fn a_person_retrying_its_run_accepts_it() {
    let w = world("mcp-person-retry").await;
    let issue = w.outside_with_failed_run(1).await;
    person(&w, "retry_run", json!({ "task": issue.to_string() }))
        .await
        .unwrap();
    assert_eq!(w.runs(issue).await, 2, "the agent runs again");
    w.assert_accepted(issue, 1, "retry_run").await;
}

#[tokio::test]
async fn a_person_giving_it_a_milestone_accepts_it() {
    let w = world("mcp-person-milestone").await;
    let issue = w.outside(1).await;
    let milestone = w.milestone().await;
    let asked = json!({ "task": issue.to_string(), "milestone": milestone.to_string() });
    person(&w, "set_milestone", asked).await.unwrap();
    w.assert_accepted(issue, 1, "set_milestone").await;
}

#[tokio::test]
async fn a_person_moving_its_parent_accepts_it() {
    let w = world("mcp-person-parent").await;
    let parent = w.plain(1).await;
    let subs = [w.plain(2).await, w.outside(3).await];
    w.family(parent, &subs).await;
    person(&w, "move_task", to(parent, "todo")).await.unwrap();
    for sub in subs {
        assert_eq!(w.status(sub).await, "todo");
    }
    w.assert_accepted(subs[1], 3, "moving the parent").await;
}

/// Cancelling, clearing the milestone and a retry with nothing to retry do
/// not say the task is wanted.
#[tokio::test]
async fn a_person_who_does_none_of_those_accepts_nothing() {
    let w = world("mcp-person-no").await;
    let (cancelled, cleared, never_ran) =
        (w.outside(1).await, w.outside(2).await, w.outside(3).await);
    person(&w, "abandon_task", dropped(cancelled))
        .await
        .unwrap();
    let asked = json!({ "task": cleared.to_string(), "milestone": "none" });
    person(&w, "set_milestone", asked).await.unwrap();
    let asked = json!({ "task": never_ran.to_string() });
    let said = refusal(person(&w, "retry_run", asked).await);
    assert_eq!(said, "HUB-3 has no run to retry");
    for issue in [cancelled, cleared, never_ran] {
        assert!(w.awaits(issue).await);
    }
}
