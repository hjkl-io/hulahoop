//! Acceptance tests for "Set how sure the decision model must be where it is
//! connected": what the bar does to a reading.
//!
//! The contract these tests fix:
//! - One bar per connection decides every reading: a turn's stop, a failure,
//!   why a task is stuck. At 0.8, the default, a reading of 0.85 is acted on;
//!   at 0.9 it is not. A bar under the default lets a weaker reading act.
//! - A bar set in the app holds for the next reading, with no restart: every
//!   test here sets it between two readings of one running server.
//! - The note on a stopped task names the bar in force and where it is set.
//! - A decision keeps what was true when it was read (`used`), and the note
//!   keeps the bar of its moment.

use super::{built, choice, fixture, reads, Fixture, ASKS};
use serde_json::json;
use uuid::Uuid;

/// The note's last sentence: where a person changes the bar.
const WHERE_IT_IS_SET: &str =
    "How sure Jev must be is set on the Decision model card in Connectors.";

/// An error Hulahoop has no reading of its own for.
const UNKNOWN_ERROR: &str = "the agent exited with Some(1).";

impl Fixture {
    async fn set_bar(&self, bar: f64) {
        let mutation = format!("mutation {{ setDecisionBar(bar: {bar}) {{ bar }} }}");
        let saved = self
            .gql(mutation)
            .await
            .unwrap_or_else(|refusal| panic!("setDecisionBar({bar}) was refused: {refusal}"));
        assert_eq!(saved["setDecisionBar"]["bar"], bar, "{saved}");
    }

    /// A new task whose Developer turn is recorded `done` and read by the
    /// model as it answers now.
    async fn another_done_turn(&self) -> (Uuid, Uuid) {
        let (task, run) = self.in_progress().await;
        self.ends(run, "done", built(ASKS)).await;
        (task, run)
    }

    /// A new task whose Developer turn fails for a reason only the model can
    /// read: its run.
    async fn failed_turn(&self) -> Uuid {
        let (_, run) = self.in_progress().await;
        self.complete(run, json!({"status": "failed", "error": UNKNOWN_ERROR}))
            .await;
        run
    }

    /// Whether the run's `failure` answer was acted on, and the category the
    /// run was given.
    async fn failure_of(&self, run: Uuid) -> (bool, Option<String>) {
        sqlx::query_as("select d.used, r.failure_category from decisions d join runs r on r.id = d.run_id where d.run_id = ? and d.kind = 'failure'")
            .bind(run)
            .fetch_one(&self.engine.db.pool)
            .await
            .expect("the failure was read and stored")
    }

    /// How many readings of why the run left its task stuck were kept.
    async fn stuck_readings(&self, run: Uuid) -> i64 {
        sqlx::query_scalar("select count(*) from run_readings where run_id = ?")
            .bind(run)
            .fetch_one(&self.engine.db.pool)
            .await
            .unwrap()
    }
}

/// Done when 1, a turn's stop: a reading of 0.85 stops a done turn at the
/// default bar and does not at 0.9.
#[tokio::test]
async fn a_bar_of_0_9_lets_a_turn_read_at_0_85_go_on_and_0_8_stops_it() {
    let f = fixture().await;
    let (stopped, run) = f
        .done_turn_read_as(ASKS, reads("done", 0.95, "an_answer", 0.85))
        .await;
    f.assert_stopped(stopped, run, &["unable to go on"]).await;

    f.set_bar(0.9).await;
    let (went_on, run) = f.another_done_turn().await;
    f.assert_moved_on(went_on).await;
    let rows = f.decisions(run).await;
    assert_eq!(rows.len(), 2, "still read and stored: {rows:?}");
    assert!(rows.iter().all(|row| !row.4), "none is used: {rows:?}");

    f.set_bar(0.8).await;
    let (stopped, run) = f.another_done_turn().await;
    f.assert_stopped(stopped, run, &["unable to go on"]).await;
}

/// The ending question is weighed by the same bar as the need.
#[tokio::test]
async fn the_bar_holds_for_the_ending_too() {
    let f = fixture().await;
    f.connect_model().await;
    f.set_bar(0.9).await;
    f.model_reads(reads("could_not_do", 0.85, "nothing", 0.6));
    let (task, _) = f.another_done_turn().await;
    f.assert_moved_on(task).await;

    f.model_reads(reads("could_not_do", 0.9, "nothing", 0.6));
    let (task, run) = f.another_done_turn().await;
    f.assert_stopped(task, run, &["could not be done"]).await;
}

/// A bar under the default is not held up by it.
#[tokio::test]
async fn a_bar_under_the_default_stops_on_a_weaker_reading() {
    let f = fixture().await;
    f.connect_model().await;
    f.set_bar(0.6).await;
    f.model_reads(reads("done", 0.95, "an_answer", 0.65));
    let (task, run) = f.another_done_turn().await;
    f.assert_stopped(task, run, &["(0.65; it acts at 0.60 or more)"])
        .await;
}

/// Done when 1, a failure's reading: 0.85 is acted on at the default bar and
/// not at 0.9.
#[tokio::test]
async fn a_bar_of_0_9_leaves_a_failure_read_at_0_85_alone_and_0_8_acts() {
    let f = fixture().await;
    f.connect_model().await;
    f.model_reads(json!({"failure": choice("rate_limit", 0.85)}));
    let acted = (true, Some("rate_limit".to_string()));
    let run = f.failed_turn().await;
    assert_eq!(f.failure_of(run).await, acted, "at the default");

    f.set_bar(0.9).await;
    let run = f.failed_turn().await;
    let (used, category) = f.failure_of(run).await;
    assert!(!used, "0.85 is under the bar of 0.9");
    assert_ne!(category.as_deref(), Some("rate_limit"));

    f.set_bar(0.8).await;
    let run = f.failed_turn().await;
    assert_eq!(f.failure_of(run).await, acted, "at 0.8 again");
}

/// One number for every question: why a task is stuck is weighed by it too.
#[tokio::test]
async fn the_bar_holds_for_why_a_task_is_stuck() {
    let f = fixture().await;
    f.connect_model().await;
    f.model_reads(json!({
        "failure": choice("task", 0.98),
        "stuck_cause": choice("conflict", 0.85),
        "stuck_line": choice("e", 0.95),
    }));
    let run = f.failed_turn().await;
    assert_eq!(f.stuck_readings(run).await, 1, "kept at the default");

    f.set_bar(0.9).await;
    let run = f.failed_turn().await;
    assert_eq!(f.stuck_readings(run).await, 0, "0.85 is under 0.9");
}

/// The plan's D4 and D5: the note names the bar in force and where it is set,
/// and raising the bar afterwards rewrites neither the note nor `used`.
#[tokio::test]
async fn the_stop_note_names_the_bar_and_keeps_it_when_the_bar_changes() {
    let f = fixture().await;
    let (task, run) = f
        .done_turn_read_as(ASKS, reads("done", 0.95, "an_answer", 0.83))
        .await;
    let note = f
        .assert_stopped(task, run, &["(0.83; it acts at 0.80 or more)"])
        .await;
    assert!(note.ends_with(WHERE_IT_IS_SET), "{note}");

    f.set_bar(0.95).await;
    let after = f
        .assert_stopped(task, run, &["it acts at 0.80 or more"])
        .await;
    assert_eq!(after, note, "the note keeps the bar of its moment");
    let shown = f
        .gql(format!(
            r#"{{ issue(id: "{task}") {{ stoppedTurn {{ runId }} }} }}"#
        ))
        .await
        .expect("stoppedTurn is served");
    assert_eq!(shown["issue"]["stoppedTurn"]["runId"], run.to_string());
}
