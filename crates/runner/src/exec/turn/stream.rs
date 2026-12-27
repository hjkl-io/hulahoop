//! Running the harness and streaming what it says into the run's transcript,
//! until it ends, is stopped or runs out of time.

use super::ending::harness_ending;
use super::room::{out_of_time, room_wait_message, RoomClock};
use super::*;
use crate::live;
use crate::live::LiveDiffSource;
use hulahoop_core::credential;
use std::fs::OpenOptions;
use std::io::BufWriter;
use std::sync::{Arc, Mutex};
use std::thread;
use tokio::time;

impl Executor {
    /// Runs the harness in `checkout` and streams what it says into the run's
    /// transcript, until it ends, is stopped or runs out of time.
    #[allow(clippy::too_many_arguments)]
    #[expect(
        clippy::too_many_lines,
        reason = "longer than the limit when it was set; split it"
    )]
    pub(super) async fn spawn_and_stream(
        &self,
        run_id: &str,
        checkout: &Path,
        artifact_dir: &Path,
        invocation: &adapter::Invocation,
        system_prompt: &str,
        message: &str,
        env: &[(String, String)],
        wall_clock_minutes: i64,
        live_diff: Option<LiveDiffSource>,
        redactor: &Redactor,
        watch: &RunWatch,
        confine: Option<&Confinement>,
    ) -> Result<Outcome> {
        let meter = &watch.meter;
        let pid_slot = Arc::new(AtomicI64::new(0));
        let pgid_slot = Arc::new(AtomicI64::new(0));
        let (line_tx, mut line_rx) = mpsc::unbounded_channel::<(String, String)>();

        // The transcript shows the task message from here, whichever harness
        // runs: not every one echoes it. Best-effort, like the stdout lines.
        let _ = self
            .client
            .event(
                run_id,
                "prompt",
                json!({ "text": redactor.redact(message) }),
            )
            .await;

        let mut child = adapter::spawn(invocation, checkout, env, confine, Some(meter))?;
        let pid = child.id() as i64;
        pid_slot.store(pid, Ordering::SeqCst);
        pgid_slot.store(pid, Ordering::SeqCst);
        tracing::info!(run_id, pid, program = %invocation.program, "agent started");

        // The agent leads its own process group, and everything it starts is in
        // it: sampling the group on every heartbeat is what the run used. The
        // group is killed if the server stops the run.
        watch.enter(pid);
        meter.agent_is(pid);
        meter.agent_runs(true);
        meter.sample(pid);
        self.beat(run_id, pid, watch).await;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("agent has no stdout"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| anyhow!("agent has no stderr"))?;

        // stdout carries JSONL events; stderr carries the agent's own noise.
        let tx_stdout = line_tx.clone();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let _ = tx_stdout.send(("stdout".into(), line));
            }
        });
        let tx_stderr = line_tx.clone();
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = tx_stderr.send(("stderr".into(), line));
            }
        });
        drop(line_tx);

        let wall_clock = Duration::from_secs((wall_clock_minutes as u64).saturating_mul(60));
        let started = Instant::now();
        let mut transcript = Transcript {
            forbidden: vec![system_prompt.to_string(), message.to_string()],
            ..Default::default()
        };
        let mut outcome = Outcome::default();

        let heartbeat_every = Duration::from_secs(hulahoop_core::HEARTBEAT_INTERVAL_SECS as u64);
        let mut next_heartbeat = Instant::now() + heartbeat_every;
        let mut room = RoomClock::default();
        // The transcript is an artifact the review screen reads, so it is written
        // where the server expects it while the run is still going.
        // A reminder pass adds to the first pass's transcript.
        let agent_log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(artifact_dir.join("agent.jsonl"))
            .ok()
            .map(|file| Arc::new(Mutex::new(BufWriter::new(file))));
        let mut log_bytes = 0usize;
        let mut artifact_limit_hit = false;

        // The working diff is taken every few seconds while the agent works, so
        // a person can watch the change grow. It runs beside this loop, so the
        // heartbeat and the output never wait on it; dropping it stops it.
        let _live_diff = live_diff.map(|source| {
            live::spawn(
                self.client.clone(),
                run_id.to_string(),
                source,
                Duration::from_secs(hulahoop_core::LIVE_DIFF_INTERVAL_SECS),
                Duration::from_secs(hulahoop_core::LIVE_DIFF_TIMEOUT_SECS),
            )
        });

        loop {
            let wait = next_heartbeat.saturating_duration_since(Instant::now());
            tokio::select! {
                message = line_rx.recv() => {
                    match message {
                        Some((stream, line)) => {
                            log_bytes += line.len();
                            // Nothing the agent printed leaves the runner with
                            // the run's own keys or tokens in it.
                            let line = redactor.redact(&line);
                            if stream == "stdout" {
                                if let Some(log) = &agent_log {
                                    use std::io::Write;
                                    if let Ok(mut handle) = log.lock() {
                                        let _ = writeln!(handle, "{line}");
                                        let _ = handle.flush();
                                    }
                                }
                            }
                            if stream == "stdout" {
                                transcript.feed(&line);
                                self.say_first_words(run_id, &watch.first_words, &transcript).await;
                            }
                            outcome.lines.push(line.clone());
                            let _ = self
                                .client
                                .event(run_id, if stream == "stdout" { "stdout" } else { "stderr" }, json!({ "line": line }))
                                .await;
                        }
                        None => break,
                    }
                }
                _ = time::sleep(wait) => {
                    meter.sample(pid);
                    self.beat(run_id, pid, watch).await;
                    room.tick(watch, heartbeat_every);
                    next_heartbeat = Instant::now() + heartbeat_every;
                }
            }
            match out_of_time(started.elapsed(), room.waited(), wall_clock) {
                Some(StopKind::RoomWait) => {
                    kill_run(pid, meter);
                    outcome.stopped(StopKind::RoomWait, room_wait_message());
                    break;
                }
                Some(_) => {
                    outcome.timed_out = true;
                    kill_run(pid, meter);
                    break;
                }
                None => {}
            }
            if let Some((kind, stop)) = watch.memory_stop() {
                kill_run(pid, meter);
                outcome.stopped(kind, stop.to_string());
                break;
            }
            if watch.is_out_of_disk() {
                kill_run(pid, meter);
                outcome.stopped(StopKind::Disk, DISK_NEARLY_FULL.to_string());
                break;
            }
            if log_bytes as u64 > hulahoop_core::ARTIFACT_LIMIT_BYTES {
                artifact_limit_hit = true;
                kill_run(pid, meter);
                outcome.stopped(
                    StopKind::OutputLimit,
                    format!(
                        "the run wrote more than {} MB of output and was stopped",
                        hulahoop_core::ARTIFACT_LIMIT_BYTES / (1024 * 1024)
                    ),
                );
                break;
            }
        }
        meter.agent_runs(false);
        watch.first_words.forget();
        outcome.waited = room.waited();

        if outcome.timed_out {
            outcome.stopped(
                StopKind::Timeout,
                format!(
                    "the agent did not finish within {wall_clock_minutes} minutes and was stopped"
                ),
            );
        }

        // One last sample before the agent is reaped: until then it is still in
        // the table, with the CPU time of every child it reaped itself.
        meter.sample(pid);
        // Drain whatever the process wrote between the last read and its exit.
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => time::sleep(Duration::from_millis(100)).await,
                Err(error) => {
                    watch.leave();
                    return Err(error.into());
                }
            }
        };
        // The agent's group is gone, and its number free for the system to
        // hand out again: neither this runner nor a cancel on the server may
        // signal it from now on.
        watch.leave();
        let _ = self.client.heartbeat(run_id, Some(0), Some(0)).await;
        outcome.exit_code = status.and_then(|s| s.code()).map(i64::from);
        if outcome.exit_code != Some(0) && outcome.error.is_none() && !outcome.timed_out {
            let tail: Vec<&str> = outcome
                .lines
                .iter()
                .rev()
                .take(15)
                .map(String::as_str)
                .collect();
            outcome.quit = true;
            outcome.session_expired = tail.iter().any(|line| credential::session_expired(line));
            let tail: Vec<&str> = tail.into_iter().rev().collect();
            let (kind, error) = harness_ending(status, &tail);
            outcome.stopped(kind, error);
        }
        // The body is the handover, shown to people. Nothing is read out of
        // it: the turn's result comes from its tool calls.
        outcome.final_text = transcript.final_text();
        if artifact_limit_hit {
            // Complete_run rejects an over-limit artifact dir on its own, but the
            // runner is the one that saw the size grow.
            if outcome.error.is_none() {
                outcome.stopped(StopKind::OutputLimit, "artifact limit reached".into());
            }
        }
        Ok(outcome)
    }
}
