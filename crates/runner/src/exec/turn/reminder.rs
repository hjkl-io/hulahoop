//! The reminder: a turn that ended cleanly without the tool call it owed is
//! asked for it once more, in the same harness session.

use super::super::login_sync::LoginSync;
use super::*;
use crate::live::LiveDiffSource;
use std::fs;

/// The turn's plan: `plan.md` in the artifact directory, when it is there, not
/// blank and not oversized.
pub(in crate::exec) fn read_plan(artifact_dir: &Path) -> Option<String> {
    let path = artifact_dir.join("plan.md");
    if fs::metadata(&path).ok()?.len() > hulahoop_core::COMPLETION_PLAN_LIMIT as u64 {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    (!text.trim().is_empty()).then_some(text)
}

/// What a reminder pass needs to start the harness again, in the same
/// session and the same place as the first pass.
pub(super) struct ReminderPass<'a> {
    pub(super) adapter: Adapter,
    pub(super) model: &'a str,
    pub(super) prompt_file: &'a Path,
    pub(super) tools: &'a RunTools,
    /// Where the tools answer, and the run's token for them.
    pub(super) mcp_url: &'a str,
    pub(super) mcp_token: &'a str,
    pub(super) home: &'a Path,
    /// The first pass's invocation, whose program is already resolved.
    pub(super) first: &'a adapter::Invocation,
    pub(super) workdir: &'a Path,
    pub(super) artifact_dir: &'a Path,
    pub(super) system_prompt: &'a str,
    pub(super) env: &'a [(String, String)],
    pub(super) redactor: &'a Redactor,
    pub(super) confine: Option<&'a Confinement>,
    pub(super) wall_clock_minutes: i64,
    /// When the first pass started, so the reminder stays inside the turn's
    /// wall clock.
    pub(super) started: Instant,
    /// Whether the turn changed files, so it owes a commit title.
    pub(super) changed: bool,
    /// What the live diff of a second try reads, when git can read the checkout.
    pub(super) live_diff: Option<LiveDiffSource>,
    /// The watcher of the home's sign-in, when the run holds one that refreshes.
    pub(super) login_sync: Option<&'a LoginSync>,
}

/// Whether a turn ended cleanly enough to be asked for a call it owed.
pub(super) fn may_remind(outcome: &Outcome, watch: &RunWatch) -> bool {
    outcome.exit_code == Some(0)
        && !outcome.timed_out
        && outcome.error.is_none()
        && !watch.is_stopped()
}

impl Executor {
    /// Asks a turn once more, in the same harness session, for the tool call
    /// it owed: a verdict or a question always, and a commit title when it
    /// changed files. Nothing is read from its closing message instead.
    ///
    /// Only a turn with tools that ended cleanly is asked. Tools that no
    /// longer answer fail the run as a failure of the host. The reminder
    /// pass itself never fails the run: whatever is still missing, the
    /// server decides what that means.
    pub(super) async fn remind_if_owed(
        &self,
        run_id: &str,
        watch: &RunWatch,
        outcome: &mut Outcome,
        pass: ReminderPass<'_>,
    ) {
        if !may_remind(outcome, watch) {
            return;
        }
        let recorded = match self.client.turn_result(run_id).await {
            Ok(recorded) => recorded,
            Err(error) => {
                tracing::warn!(%error, run_id, "could not ask what the turn recorded; not reminding it");
                return;
            }
        };
        let given = |value: &Option<String>| value.as_deref().is_some_and(|v| !v.trim().is_empty());
        let owes_result =
            !given(&recorded.verdict) && !given(&recorded.question) && !given(&recorded.return_to);
        let owes_title = pass.changed && !given(&recorded.commit_title);
        if !owes_result && !owes_title {
            return;
        }
        if let Err(reason) = tools::check(
            self.client.http(),
            pass.mcp_url,
            pass.mcp_token,
            tools::VERDICT_TOOL,
        )
        .await
        {
            outcome.stopped(
                StopKind::ToolsUnreachable,
                tools::unreachable_error(&reason),
            );
            return;
        }
        let message = adapter::reminder_message(owes_result, owes_title);
        let session = adapter::Session {
            id: run_id,
            home: pass.home,
            pass: adapter::Pass::Reminder,
        };
        let invocation = match adapter::invocation(
            pass.adapter,
            pass.model,
            pass.prompt_file,
            &message,
            Some(pass.tools),
            Some(&session),
        ) {
            // The first pass already found the program inside the sandbox.
            Ok(invocation) => adapter::Invocation {
                program: pass.first.program.clone(),
                ..invocation
            },
            Err(error) => {
                tracing::warn!(%error, run_id, "could not build the reminder");
                return;
            }
        };
        let used = pass.started.elapsed().saturating_sub(outcome.waited);
        let used = (used.as_secs() / 60) as i64;
        let minutes =
            hulahoop_core::TOOL_REMINDER_MINUTES.min((pass.wall_clock_minutes - used).max(1));
        outcome.reminded = true;
        let reminder = self
            .spawn_and_stream(
                run_id,
                pass.workdir,
                pass.artifact_dir,
                &invocation,
                pass.system_prompt,
                &message,
                pass.env,
                minutes,
                None,
                pass.redactor,
                watch,
                pass.confine,
            )
            .await;
        match reminder {
            Ok(reminder) => {
                if reminder.exit_code != Some(0) || reminder.error.is_some() {
                    tracing::warn!(run_id, error = ?reminder.error, "the reminder pass did not end cleanly");
                }
                outcome.lines.extend(reminder.lines);
                if outcome.final_text.trim().is_empty() {
                    outcome.final_text = reminder.final_text;
                }
            }
            Err(error) => tracing::warn!(%error, run_id, "the reminder pass could not run"),
        }
    }
}
