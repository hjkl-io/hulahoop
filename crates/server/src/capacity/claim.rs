//! Handing a queued run to a runner: the line's order, who fits, and why the
//! rest wait.

use super::light::Passing;
use super::predicted::Predicted;
use super::reason::Reason;
use super::standing::standing_of;
use super::{admit, fit, short_of, Capacity, Need, Short, ShortOf};
use crate::engine::Engine;
use crate::model::Run;
use crate::rank::{self, Standing};
use crate::services::RunService;
use anyhow::Result;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

impl Engine {
    /// Hands a queued run to the runner, with the need it was admitted on so
    /// the runner keeps that much room for it. Without a capacity (an older
    /// runner) the oldest queued run goes, as it always did. With one, queued
    /// runs are tried in the line's order (see [`rank`]) and the first that
    /// fits goes; every run passed over is told why it waits. The first run
    /// refused for room holds the line at once: after it only a light turn
    /// may start, within the cap in [`light`]. It holds even when it fits no
    /// runner beside others: the runner drains, and an idle runner takes it.
    #[expect(
        clippy::too_many_lines,
        reason = "longer than the limit when it was set; split it"
    )]
    pub async fn claim_run(
        &self,
        runner_id: &str,
        capacity: Option<Capacity>,
    ) -> Result<Option<(Run, Need)>> {
        let Some(capacity) = capacity else {
            let candidate = RunService::new(&self.db).oldest_queued().await?;
            let Some(run) = candidate else {
                return Ok(None);
            };
            let need = self
                .predict_or_default(&run)
                .await
                .at_least(run.memory_floor_bytes);
            return Ok(self.take(run.id, runner_id).await?.map(|run| (run, need)));
        };
        if !self.report_capacity(&capacity).await? {
            return Ok(None);
        }

        let live_on_runner = RunService::new(&self.db).running_on(runner_id).await?;
        // The runner knows its own live runs best; the table is the fallback
        // for a runner that does not say.
        let live_on_runner = capacity.running.unwrap_or(live_on_runner.max(0) as u32);

        let busy: HashSet<Uuid> = RunService::new(&self.db)
            .tasks_with_a_running_run()
            .await?
            .into_iter()
            .collect();
        let now = Utc::now();
        let queued = rank::order(self.queued_with_standing().await?);
        let mut predicted = Predicted::new();
        // The reason every later run waits, once a run refused for room holds
        // the line.
        let mut waiting: Option<Reason> = None;
        let mut passing = Passing::default();
        let mut position = 0;
        // What the first run tried lacks, for the Tasks page.
        let mut short: Option<Short> = None;
        for (standing, run) in queued {
            if busy.contains(&run.issue_id) {
                RunService::new(&self.db)
                    .set_wait(run.id, &Reason::OtherRun.said(1))
                    .await?;
                continue;
            }
            // A held run waits for its time with its own reason, and holds
            // back nothing behind it.
            if run.held_at(now) {
                continue;
            }
            position += 1;
            let predicted_need = self
                .need_of(&run, &mut predicted)
                .await
                .at_least(run.memory_floor_bytes);
            let hold = waiting.clone();
            let passed = hold.is_some();
            if let Some(hold) = hold {
                let past = self
                    .past_hold(
                        hold,
                        &predicted_need,
                        runner_id,
                        &capacity,
                        &mut passing,
                        &mut predicted,
                    )
                    .await?;
                if let Some(reason) = past {
                    RunService::new(&self.db)
                        .set_wait(run.id, &reason.said(position))
                        .await?;
                    continue;
                }
            }
            // What it needs with the cores it would get here.
            let (mut need, narrow) = fit(predicted_need, &capacity, live_on_runner);
            need.rank = Some(standing.to_rank());
            match admit(&need, &capacity, live_on_runner).and_then(|()| narrow.map_or(Ok(()), Err))
            {
                Ok(()) => {
                    if let Some(claimed) = self.take(run.id, runner_id).await? {
                        tracing::info!(
                            run_id = %claimed.id,
                            memory = need.memory_bytes,
                            disk = need.disk_bytes,
                            cpu = need.cpu_cores,
                            max_cores = need.max_cores,
                            basis = need.basis,
                            "claimed a run that fits"
                        );
                        self.note_short(None);
                        return Ok(Some((claimed, need)));
                    }
                }
                Err(reason) => {
                    // A run measured by cores waits for what starts it on
                    // half its share, the figure the Tasks bar shows too.
                    let reason = match short_of(predicted_need, &capacity, live_on_runner) {
                        Some((ShortOf::Memory, bytes)) => {
                            reason.needing(capacity.memory_bytes.saturating_add(bytes))
                        }
                        _ => reason,
                    };
                    if position == 1 {
                        short = reason.short().map(|(of, bytes)| Short {
                            of,
                            bytes,
                            reason: reason.sentence(),
                        });
                    }
                    RunService::new(&self.db)
                        .set_wait(run.id, &reason.said(position))
                        .await?;
                    // A run let through a hold holds back nothing behind it.
                    if passed {
                        continue;
                    }
                    passing.refused(&standing.key, &reason);
                    waiting = Some(Reason::Behind {
                        key: standing.key.clone(),
                    });
                }
            }
        }
        self.note_short(short);
        Ok(None)
    }

    /// Keeps what the first queued run is short of beside the runner's last
    /// report.
    pub(super) fn note_short(&self, short: Option<Short>) {
        if let Ok(mut report) = self.runner_capacity.lock() {
            if let Some(report) = report.as_mut() {
                report.short = short;
            }
        }
    }

    /// The queued runs, each with where its task stands, in no particular
    /// order. One query reads the tasks and their milestones' dates.
    pub(super) async fn queued_with_standing(&self) -> Result<Vec<(Standing, Run)>> {
        let service = RunService::new(&self.db);
        let runs = service.queued().await?;
        let mut tasks: HashMap<Uuid, _> = service
            .queued_tasks()
            .await?
            .into_iter()
            .map(|task| (task.run_id, task))
            .collect();
        Ok(runs
            .into_iter()
            .filter_map(|run| {
                let task = tasks.remove(&run.id)?;
                Some((standing_of(task, &run), run))
            })
            .collect())
    }

    /// Claims one queued run atomically: a second claimer finds it taken.
    async fn take(&self, run_id: Uuid, runner_id: &str) -> Result<Option<Run>> {
        if !RunService::new(&self.db).claim(run_id, runner_id).await? {
            return Ok(None);
        }
        let run = RunService::new(&self.db).get(run_id).await?;
        // A claimed run is work begun, which a parent's status reads.
        self.follow_family(run.issue_id).await;
        Ok(Some(run))
    }
}
