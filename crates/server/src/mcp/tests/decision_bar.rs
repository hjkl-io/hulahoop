//! `set_decision_bar` is Lumi's only when a person asks in the conversation,
//! and its Undo sets the bar that was in force before it.

use crate::decision;
use crate::decisions::tests::{stage, Stage, KEY};
use crate::mcp::effects::ASKED_ONLY;
use crate::mcp::lumi_caller::{LumiAsk, Origin};
use crate::mcp::tools::{self, Kind};
use crate::mcp::{run_call, Caller, Touched};
use anyhow::Result;
use serde_json::{json, Value};
use uuid::Uuid;

/// `tool` called by Lumi for the owner, as `handle` calls it.
async fn lumi_calls(
    stage: &Stage,
    origin: Origin,
    tool: &str,
    arguments: Value,
) -> (Result<Value>, Touched) {
    let db = &stage.engine.db;
    let caller = Caller::Lumi {
        user: db.local_user_id().await.unwrap(),
        ask: LumiAsk {
            job: Uuid::now_v7(),
            workspace: db.seed_local().await.unwrap(),
            origin,
        },
    };
    let found =
        tools::find(Kind::Person, tool, false).unwrap_or_else(|| panic!("{tool} is a person tool"));
    let args = tools::validate(found, Some(&arguments)).unwrap();
    let mut touched = Touched::default();
    let result = run_call(&stage.engine, &caller, tool, &args, &mut touched).await;
    (result, touched)
}

/// The bar `read_decision_model` gives; a routine may read it.
async fn bar(stage: &Stage) -> Value {
    let (read, _) = lumi_calls(stage, Origin::Routine, "read_decision_model", json!({})).await;
    read.unwrap()["bar"].clone()
}

async fn connected(tag: &str) -> Stage {
    let mut stage = stage(tag).await;
    stage.engine.opencode_models_url = String::new();
    stage
        .engine
        .set_agent_key(decision::ENTRY, KEY)
        .await
        .unwrap();
    stage
}

#[tokio::test]
async fn undoing_a_set_bar_puts_back_the_one_before_it() {
    let stage = connected("bar-undo").await;
    for (before, after) in [(0.8, 0.9), (0.9, 0.65)] {
        assert_eq!(bar(&stage).await, before);
        let arguments = json!({"bar": after});
        let (set, touched) =
            lumi_calls(&stage, Origin::Conversation, "set_decision_bar", arguments).await;
        assert_eq!(set.unwrap()["bar"], after);
        let undo = touched.undo.expect("a set bar can be put back");
        assert_eq!(
            (undo.tool, &undo.arguments),
            ("set_decision_bar", &json!({"bar": before}))
        );

        let (undone, _) = lumi_calls(
            &stage,
            Origin::Conversation,
            undo.tool,
            undo.arguments.clone(),
        )
        .await;
        assert_eq!(undone.unwrap()["bar"], before);
        let arguments = json!({"bar": after});
        lumi_calls(&stage, Origin::Conversation, "set_decision_bar", arguments)
            .await
            .0
            .unwrap();
    }
}

#[tokio::test]
async fn a_routine_may_not_set_the_bar() {
    let stage = connected("bar-routine").await;
    let arguments = json!({"bar": 0.9});
    let (refused, _) = lumi_calls(&stage, Origin::Routine, "set_decision_bar", arguments).await;
    assert_eq!(format!("{:#}", refused.unwrap_err()), ASKED_ONLY);
    assert_eq!(bar(&stage).await, 0.8, "the bar stays");
}
