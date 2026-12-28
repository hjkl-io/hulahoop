//! Completing a run: recording what it reported and moving its task on.

use crate::engine::diff_size::diff_size;
use crate::engine::returns::TurnReturn;
use crate::engine::stop_kind::final_stop;
use crate::engine::turn_reading::turn_marker;
use crate::engine::*;
use crate::repo_choice;
use crate::services::runs::Finished;
use crate::services::{ArtifactService, IssueService, RunService};
use crate::split_proposals::Turn;
use std::fs;
use std::path::Path;

impl Engine {
    /// Records what a run reported and moves its task on from there.
    #[expect(
        clippy::too_many_lines,
        reason = "longer than the limit when it was set; split it"
    )]
    pub async fn complete_run(&self, run_id: Uuid, mut payload: RunCompletion) -> Result<Run> {
        let run = RunService::new(&self.db).get(run_id).await?;
        // What the run used is kept whatever happens below: a completion the
        // server then fails to process still measured the host.
        self.record_resources(
            run_id,
            payload.peak_memory_bytes,
            payload.cpu_cores,
            payload.disk_growth_bytes,
            payload.resource_scope.as_deref(),
            (payload.peak_process_bytes, payload.cores_allowed),
        )
        .await?;
        if let Some(sandbox) = payload.sandbox.as_deref() {
            RunService::new(&self.db)
                .set_sandbox(run_id, sandbox)
                .await?;
        }
        // A person cancelled it: the runner's report of the killed agent (exit 143
        // and its last output) must not turn the cancel into a failure.
        if run.status_enum() == RunStatus::Cancelled {
            return Ok(run);
        }
        // How the turn ended is what it recorded through the tools, and
        // nothing else. Only a run an old runner started before the upgrade
        // may still carry what that runner read out of its closing message.
        let mut returning = None;
        match RunService::new(&self.db).turn_result(run_id).await? {
            Some(result) if result.question.is_some() => {
                payload.question = result.question;
                payload.verdict = None;
            }
            Some(result) if result.verdict.is_some() => {
                payload.verdict = result.verdict;
                payload.question = None;
            }
            Some(result) if result.return_reason.is_some() => {
                returning = TurnReturn::of(&result);
                payload.verdict = None;
                payload.question = None;
            }
            _ if self.legacy_marker_run(&run).await? => {}
            _ => {
                payload.verdict = None;
                payload.question = None;
            }
        }
        let issue = IssueService::new(&self.db).get(run.issue_id).await?;
        let status = RunStatus::parse(&payload.status)
            .ok_or_else(|| anyhow!("unknown run status {}", payload.status))?;

        // What the agent said when it finished, trimmed to a length a person will
        // read. Kept on the run, shown as a comment, handed to the next turn.
        let summary: Option<String> = {
            let body = payload.body.trim();
            let mut text: String = body.chars().take(SUMMARY_CHARS).collect();
            let dropped = body.chars().count().saturating_sub(SUMMARY_CHARS);
            if dropped > 0 {
                text.push_str(&format!(
                    "\n\n[summary trimmed: {dropped} characters dropped]"
                ));
            }
            (!text.is_empty()).then_some(text)
        };

        // A plan is the turn's work, so it counts as saying something.
        let plan = payload
            .plan
            .as_deref()
            .filter(|plan| !plan.trim().is_empty());

        // The runner reports the paths it saw; the diff is the fallback because a
        // runner that crashed before naming them still left a patch behind.
        let changed_paths = if payload.changed_paths.is_empty() {
            diff::summarize(&payload.diff).files
        } else {
            payload.changed_paths.clone()
        };
        let gated = self
            .gated_files(run.repo_id, &payload.environment_files)
            .await?;
        let verdict = diff::classify(&payload.diff, &gated);
        let size = diff_size(&payload, &verdict.summary);
        let diff_sha = sha256_hex(payload.diff.as_bytes());
        let artifact_dir = Path::new(&run.artifact_dir);
        fs::create_dir_all(artifact_dir)?;
        fs::write(artifact_dir.join("diff.patch"), &payload.diff)?;
        let usage = self.run_usage(&run, payload.transcript.as_deref()).await;
        let (tokens_in, tokens_out) = (usage.input_total(), usage.output);

        let mut flags = verdict.flags.clone();
        if payload.artifact_limit_hit {
            flags.push(RunFlag::ArtifactLimit);
        }
        let flags_json =
            serde_json::to_string(&flags.iter().map(|f| f.as_str()).collect::<Vec<_>>())?;

        let mut final_status = status;
        let mut error = payload.error.clone();

        // A run that changed nothing did no work. pi exits 0 even when its provider
        // rejected the model, so "the process ended" is not evidence that the turn ran;
        // without this, the issue sits at tests_in_progress offering a suite to freeze
        // that was never written.
        let asked = payload
            .question
            .as_deref()
            .is_some_and(|question| !question.trim().is_empty());
        let answered = payload
            .verdict
            .as_deref()
            .is_some_and(|verdict| !verdict.trim().is_empty());
        // A turn that recorded no result owed one. If it did nothing at all,
        // or its harness never reached the model, it failed. Otherwise it did
        // something, and a 44-minute review that forgot its tool call is still
        // a review: it is not failed and not guessed at; its message is posted
        // and a person decides what it meant.
        let planned = plan.is_some();
        let owed =
            final_status == RunStatus::Succeeded && !asked && !answered && returning.is_none();
        let silent = owed && changed_paths.is_empty() && summary.is_none() && !planned;
        let parked = owed && !silent && adapter_failure(&payload).is_none();
        let server_failed = owed && !parked;
        if server_failed {
            final_status = RunStatus::Failed;
            error = Some(match adapter_failure(&payload) {
                Some(reason) => format!(
                    "the agent changed no files: {reason}. Nothing was run for this turn, so the issue stays where it is; fix the agent in Settings and retry."
                ),
                None if run.repo_id.is_none() => "the agent said nothing. A task with no repository reports its work in the closing message, so a silent turn did no work; check its transcript in the run log, then retry.".to_string(),
                None => "the agent changed no files and said nothing. A turn that edits nothing did no work; check its transcript in the run log, then retry.".to_string(),
            });
        }
        let over_limit = final_status == RunStatus::Succeeded && payload.artifact_limit_hit;
        if over_limit {
            final_status = RunStatus::Failed;
            error = Some(format!(
                "the run wrote more than {} MB of artifacts and was stopped",
                hulahoop_core::ARTIFACT_LIMIT_BYTES / (1024 * 1024)
            ));
        }

        // A decision model connected reads every succeeded turn's closing
        // message, beside what the turn recorded. On a turn that recorded
        // nothing the reading is a suggestion in the note; on a work turn
        // recorded as done a sure reading can send it to a person instead.
        let reading = match summary.as_deref() {
            Some(text) if final_status == RunStatus::Succeeded && returning.is_none() => {
                let marker = turn_marker(asked, payload.verdict.as_deref());
                let facts = self
                    .turn_facts(&run, &issue, changed_paths.len(), planned)
                    .await;
                self.read_turn(&run, text, &facts, marker).await
            }
            _ => None,
        };

        let stop = final_stop(payload.stop(), final_status, server_failed, over_limit);
        let finished = Utc::now().to_rfc3339();
        RunService::new(&self.db)
            .finish(
                run_id,
                Finished {
                    status: final_status.as_str(),
                    exit_code: payload.exit_code,
                    error: error.as_deref(),
                    diff_sha: &diff_sha,
                    flags: &flags_json,
                    changed_paths: &serde_json::to_string(&changed_paths)?,
                    head_revision: payload.commit.as_deref(),
                    commit_name: payload.commit_name.as_deref(),
                    commit_email: payload.commit_email.as_deref(),
                    tokens_in,
                    tokens_out,
                    summary: summary.as_deref(),
                    finished_at: &finished,
                    stop_kind: stop.map(StopKind::as_str),
                },
            )
            .await?;
        // Whoever watches the run live sees the diff it finished with, and
        // learns from `live: false` that nothing more is coming.
        self.publish_diff(run_id);
        self.room_granted.notify_waiters();
        persist_run_metrics(&self.db, &run, &usage, stop, error.as_deref()).await?;
        // Why it failed: Hulahoop's own reading, or a decision model's when
        // one is connected and sure. A cancelled run never gets here.
        let failure = if matches!(final_status, RunStatus::Failed | RunStatus::TimedOut) {
            self.read_failed_run(&run, payload.ended()).await
        } else {
            None
        };
        // What a turn *was* is read from what it did. A turn that recorded a
        // verdict judged the work before it; anything else is work, and
        // its commit becomes the head the next turn starts from and the pull
        // request carries. Who the agent is decides none of this.
        //
        // A verdict is only a review when there is something behind the turn to
        // judge: the first turn of a status has no work before it, so its
        // verdict is a statement about its own work, and the task moves on.
        let judged = matches!(
            payload.verdict.as_deref(),
            Some("approved") | Some("changes_requested")
        ) && issue.onboards_repo_id.is_none()
            && self.run_under_review(&issue, Some(run.id)).await.is_ok();
        // An onboarding run publishes nothing, whatever its setup wrote.
        let publishes = issue.onboards_repo_id.is_none();

        // An agent that worked and said nothing leaves the next turn guessing. Its
        // closing message is the handover, so it is shown where a person reads the
        // task and handed to whoever works it next. A judgement is not a handover:
        // it is stored as the review it was, in the words the reviewer wrote. For
        // the same reason a review never writes the plan: it judges the plan, it
        // does not replace it.
        let plan_line = match plan.filter(|_| final_status == RunStatus::Succeeded && !judged) {
            Some(content) => {
                let author = self
                    .author_name("agent", Some(&run.agent_id.to_string()))
                    .await?;
                let stored = ArtifactService::new(&self.db)
                    .store_plan(&issue, content.to_string(), author, true)
                    .await?;
                Some(format!(
                    "Plan: {} (open it among the task's artifacts)",
                    stored.title
                ))
            }
            None => None,
        };
        // Ticks are a turn result: they count when the turn ends with a
        // verdict, after its plan is stored, and never fail the completion.
        if final_status == RunStatus::Succeeded && payload.verdict.is_some() {
            if let Err(error) = self.apply_checks(&issue, &run).await {
                tracing::warn!(%run_id, "ticking the checklist items the turn recorded: {error:#}");
            }
        }
        if !judged && final_status == RunStatus::Succeeded {
            let comment = match (summary.as_deref(), plan_line) {
                (Some(text), Some(line)) => Some(format!("{text}\n\n{line}")),
                (Some(text), None) => Some(text.to_string()),
                (None, line) => line,
            };
            if let Some(text) = comment.as_deref() {
                self.comment_on_run(
                    run.issue_id,
                    hulahoop_core::AuthorType::Agent,
                    Some(&run.agent_id.to_string()),
                    text,
                    false,
                    Some(run.id),
                )
                .await?;
            }
        }

        // A failed turn's return is not carried out: it falls through to
        // `act_on_failure` like any failed turn.
        if let Some(returned) = returning.filter(|_| final_status == RunStatus::Succeeded) {
            if publishes {
                self.publish_head(&issue, &run, payload.commit.as_deref(), size)
                    .await?;
            }
            self.carry_out_return(&run, &returned).await?;
            return RunService::new(&self.db).get(run_id).await;
        }

        if let Some(question) = payload.question.as_deref().filter(|q| !q.trim().is_empty()) {
            // A turn that had to choose a repository and asked instead leaves
            // the list beside its question, for the person who answers.
            let choosing = self.open_repository_choice(&issue).await?;
            let question = if choosing.is_empty() {
                question.to_string()
            } else {
                format!(
                    "{question}\n\nThe repositories of this project:\n{}",
                    repo_choice::repository_lines(&choosing)
                )
            };
            self.comment_on_run(
                run.issue_id,
                hulahoop_core::AuthorType::Agent,
                Some(&run.agent_id.to_string()),
                &question,
                true,
                Some(run.id),
            )
            .await?;
            // A turn can change the work and still ask something. What it changed
            // is the newest head all the same: the reviewer judges it, the pull
            // request shows it, whatever the person answers.
            if !judged && final_status == RunStatus::Succeeded && publishes {
                self.publish_head(&issue, &run, payload.commit.as_deref(), size)
                    .await?;
            }
            self.transition(run.issue_id, IssueEvent::Blocked).await?;
            return RunService::new(&self.db).get(run_id).await;
        }

        if parked && final_status == RunStatus::Succeeded {
            // The closing message is already on the task, just above this note.
            // What a turn changed is the newest head all the same.
            if publishes {
                self.publish_head(&issue, &run, payload.commit.as_deref(), size)
                    .await?;
            }
            let agent = self
                .author_name("agent", Some(&run.agent_id.to_string()))
                .await?;
            let note = waiting_note(
                &agent,
                payload.reminded,
                summary.is_some(),
                reading.as_ref(),
            );
            self.comment(
                run.issue_id,
                hulahoop_core::AuthorType::Server,
                None,
                &note,
                true,
            )
            .await?;
            self.transition(run.issue_id, IssueEvent::Blocked).await?;
            return RunService::new(&self.db).get(run_id).await;
        }

        if judged {
            if final_status == RunStatus::Succeeded {
                let verdict = self.record_review(&issue, &run, &payload).await?;
                // A rejection keeps the task in its status and starts the round
                // again: the document's first agent reworks, the reviewer judges
                // the new head. `Turns:` is what stops the loop.
                if verdict == "approved" {
                    if !self.settle_split(&issue, &run, Turn::Judged).await?
                        || !self.settle_repository(&issue, &run).await?
                    {
                        return RunService::new(&self.db).get(run_id).await;
                    }
                    self.advance_after_turn(run.issue_id, run.agent_id).await?;
                } else {
                    self.hand_back_for_rework(run.issue_id).await?;
                }
            } else {
                // A review that never finished judged nothing, so the task waits
                // for a person or a retry.
                self.act_on_failure(&run, payload.ended(), failure).await;
            }
        } else {
            match final_status {
                RunStatus::Succeeded if !publishes => {
                    self.finish_onboarding(&issue, &run).await?;
                }
                RunStatus::Succeeded => {
                    self.publish_head(&issue, &run, payload.commit.as_deref(), size)
                        .await?;
                    // Where the work goes next is the document's decision, not a
                    // constant in here: take the status's first move. A move into
                    // review is what earns a pull request — everything else is just
                    // the next step of the flow, and the run that lands there is the
                    // one a reviewer will be shown.
                    // The turn is spent. If the status names another agent who has
                    // not worked it yet, the task stays here and the queue moves on;
                    // only a status nobody is owed a turn in hands the task over.
                    // A turn that had to choose a repository hands over only
                    // with one, and one that proposed a split waits for a
                    // person to decide it.
                    let changed = payload.commit.is_some() || !changed_paths.is_empty();
                    let turn = Turn::of_work(planned, changed);
                    if !self.settle_split(&issue, &run, turn).await?
                        || !self.settle_repository(&issue, &run).await?
                        || self.stop_on_reading(&run, reading.as_ref()).await?
                    {
                        return RunService::new(&self.db).get(run_id).await;
                    }
                    self.advance_after_turn(run.issue_id, run.agent_id).await?;
                }
                _ => {
                    // A failed attempt changes nothing of the task's work: a
                    // person, or the one retry a lost run gets, decides what
                    // happens next.
                    self.act_on_failure(&run, payload.ended(), failure).await;
                }
            }
        }

        RunService::new(&self.db).get(run_id).await
    }
}
