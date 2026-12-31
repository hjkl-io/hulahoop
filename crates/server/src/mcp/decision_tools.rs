//! The person tools for the decision model: read what is connected and how
//! sure it must be, and set that. The rule and its refusals are the engine's
//! (`decisions/bar.rs`).

use super::tools::{required, Args, Kind, Tool, Type, When};
use super::undo::UndoCall;
use super::Touched;
use crate::auth;
use crate::decisions::DecisionSetup;
use crate::engine::Engine;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use uuid::Uuid;

pub(super) static TOOLS: &[Tool] = &[
    Tool {
        name: "read_decision_model",
        kind: Kind::Person,
        when: When::Always,
        about: "Read the decision model: whether one is in use (`active`), who serves it, which model, and how sure it must be of a reading before Hulahoop acts on it (`bar`), with the range the bar may be set in.",
        params: &[],
    },
    Tool {
        name: "set_decision_bar",
        kind: Kind::Person,
        when: When::Always,
        about: "Set how sure the decision model must be before Hulahoop acts on its reading, as the Decision model card in Connectors does. One number for every question it is asked: why a run failed, why it is stuck, whether a turn stops. Below it, Hulahoop goes on as if no decision model were connected. It holds from the next reading. Only an owner may set it, and only while a decision model is connected.",
        params: &[required("bar", Type::Decimal, "A probability from 0.50 to 0.99, kept to two decimals; 0.80 unless changed.")],
    },
];

/// Whether `tool` is one of the person tools here.
pub(super) fn offers(tool: &str) -> bool {
    TOOLS.iter().any(|offered| offered.name == tool)
}

pub(super) async fn call(
    engine: &Engine,
    user: Uuid,
    tool: &str,
    args: &Args,
    touched: &mut Touched,
) -> Result<Value> {
    match tool {
        "read_decision_model" => Ok(shown(&engine.decision_setup().await?)),
        "set_decision_bar" => {
            let bar = args.decimal("bar").context("set_decision_bar needs bar")?;
            touched.workspace = Some(auth::primary_workspace(&engine.db).await?);
            let former = engine.decision_setup().await?.bar;
            let setup = engine.set_decision_bar(user, bar).await?;
            touched.undo = Some(UndoCall {
                tool: "set_decision_bar",
                arguments: json!({ "bar": former }),
            });
            Ok(shown(&setup))
        }
        other => bail!("no decision tool {other}"),
    }
}

/// The setup as a tool gives it: the chosen source's model, never a key.
fn shown(setup: &DecisionSetup) -> Value {
    let model = setup
        .sources
        .iter()
        .find(|source| source.id == setup.source)
        .and_then(|source| source.model.as_deref());
    json!({
        "active": setup.active,
        "source": setup.source,
        "model": model,
        "bar": setup.bar,
        "bar_min": setup.bar_min,
        "bar_max": setup.bar_max,
    })
}
