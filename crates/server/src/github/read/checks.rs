//! GitHub's check runs, commit statuses and annotations read into the hub's
//! shapes.

use super::{non_empty, text};
use crate::hub::{HubCheck, HubChecks, HubCi};
use hulahoop_core::checks::is_failing_conclusion;
use hulahoop_core::runspec::CheckAnnotation;
use serde_json::Value;

/// One CI state out of check runs and the older commit statuses. A commit
/// nothing reported on is `NONE`, which the merge gate lets through.
pub(crate) fn ci_state(check_runs: &[Value], combined: &Value) -> HubCi {
    let statuses = combined["statuses"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    let combined_state = combined["state"].as_str().unwrap_or_default();
    if check_runs.is_empty() && statuses == 0 {
        return HubCi::None;
    }
    let failed = check_runs.iter().any(|run| {
        run["conclusion"]
            .as_str()
            .is_some_and(is_failing_conclusion)
    }) || (statuses > 0 && matches!(combined_state, "failure" | "error"));
    if failed {
        return HubCi::Failing;
    }
    let running = check_runs
        .iter()
        .any(|run| run["status"].as_str() != Some("completed"))
        || (statuses > 0 && combined_state == "pending");
    if running {
        HubCi::Running
    } else {
        HubCi::Passing
    }
}

/// Check runs, then commit statuses read as checks too: one that is pending is
/// still running, any other has settled with its state as the conclusion.
pub(in crate::github) fn checks_of(runs: &[Value], combined: &Value) -> HubChecks {
    let statuses = combined["statuses"].as_array().into_iter().flatten();
    HubChecks {
        state: ci_state(runs, combined),
        checks: runs
            .iter()
            .map(run_of)
            .chain(statuses.map(status_of))
            .collect(),
    }
}

/// One annotation of a check run. Never fails.
pub(in crate::github) fn note_of(note: &Value) -> CheckAnnotation {
    CheckAnnotation {
        path: text(&note["path"]),
        start_line: note["start_line"].as_i64().unwrap_or(0),
        level: text(&note["annotation_level"]),
        title: non_empty(&note["title"]),
        message: text(&note["message"]),
    }
}

fn run_of(run: &Value) -> HubCheck {
    let output = &run["output"];
    HubCheck {
        id: run["id"].as_i64(),
        name: text(&run["name"]),
        status: text(&run["status"]),
        conclusion: non_empty(&run["conclusion"]),
        url: non_empty(&run["html_url"]),
        title: non_empty(&output["title"]),
        summary: non_empty(&output["summary"]),
        notes: output["annotations_count"].as_i64().unwrap_or(0),
    }
}

fn status_of(status: &Value) -> HubCheck {
    let state = text(&status["state"]);
    let pending = state == "pending";
    HubCheck {
        id: None,
        name: text(&status["context"]),
        status: if pending { "in_progress" } else { "completed" }.to_string(),
        conclusion: (!pending).then_some(state),
        url: non_empty(&status["target_url"]),
        title: None,
        summary: non_empty(&status["description"]),
        notes: 0,
    }
}
