//! What a run is predicted to need, from the measured runs like it, and the
//! needs one claim predicts, kept so a long queue reads each history once
//! and the claim loop and the count of running light turns agree.

use super::memory::memory_of;
use super::{
    default_need, percentile, Measure, Need, CAUTIOUS, DEFAULT_CPU, DEFAULT_DISK, HISTORY,
    LATER_TURN_DISK, MIN_HISTORY, REPO_LESS_DISK,
};
use crate::engine::Engine;
use crate::model::Run;
use crate::services::{IssueService, RunService, RunnerJobService};
use anyhow::Result;
use std::collections::HashMap;
use uuid::Uuid;

/// The needs predicted during one claim, by repository, agent and whether
/// the task's checkout exists.
pub(super) type Predicted = HashMap<(Option<Uuid>, Uuid, bool), Need>;

impl Engine {
    /// The need predicted for `run`, read from `cache` or predicted and
    /// kept there; the defaults when its history cannot be read.
    pub(super) async fn need_of(&self, run: &Run, cache: &mut Predicted) -> Need {
        let later_turn = match self.checkout_exists(run).await {
            Ok(exists) => exists,
            Err(error) => {
                tracing::warn!(run_id = %run.id, %error, "could not tell whether a run's checkout exists");
                false
            }
        };
        // Runs of one repository by one agent at the same stage of their task
        // are predicted alike.
        let key = (run.repo_id, run.agent_id, later_turn);
        if let Some(need) = cache.get(&key) {
            return *need;
        }
        let need = match self
            .predict_for(run.repo_id, run.agent_id, later_turn)
            .await
        {
            Ok(need) => need,
            Err(error) => {
                tracing::warn!(run_id = %run.id, %error, "could not predict a run's need; assuming the defaults");
                default_need(run.repo_id.is_none(), later_turn)
            }
        };
        cache.insert(key, need);
        need
    }
}

impl Engine {
    /// Measured runs, newest first: on `repo` (none means repo-less runs),
    /// by `agent` when one is named. `later_turns_only` keeps the runs that
    /// were not their task's first, whose checkout already existed;
    /// `given_room_only` the runs given build room.
    async fn measured_history(
        &self,
        repo: Option<Uuid>,
        agent: Option<Uuid>,
        later_turns_only: bool,
        given_room_only: bool,
    ) -> Result<Vec<Measure>> {
        RunService::new(&self.db)
            .measured_history(repo, agent, later_turns_only, given_room_only, HISTORY)
            .await
    }

    /// The first history in `tiers` with enough runs to go on, and its name.
    async fn history_from(
        &self,
        tiers: &[(Option<Uuid>, Option<Uuid>, &'static str)],
        later_turns_only: bool,
        given_room_only: bool,
    ) -> Result<Option<(Vec<Measure>, &'static str)>> {
        for (repo, agent, basis) in tiers {
            let history = self
                .measured_history(*repo, *agent, later_turns_only, given_room_only)
                .await?;
            if history.len() >= MIN_HISTORY {
                return Ok(Some((history, basis)));
            }
        }
        Ok(None)
    }

    /// Whether the run's task already has its checkout: an earlier run of the
    /// task made it, a task that is not done or cancelled still keeps it, and
    /// no cleanup was queued for it since (a task that moved to another
    /// repository loses its checkout while it stays open).
    async fn checkout_exists(&self, run: &Run) -> Result<bool> {
        if run.repo_id.is_none() {
            return Ok(false);
        }
        let latest = RunService::new(&self.db).previous_created_at(run).await?;
        let Some(latest) = latest else {
            return Ok(false);
        };
        let cleaned = RunnerJobService::new(&self.db)
            .cleanups_since(run.issue_id, &latest)
            .await?;
        if cleaned > 0 {
            return Ok(false);
        }
        let issue = IssueService::new(&self.db).get(run.issue_id).await?;
        Ok(!issue.status_enum().is_terminal())
    }

    /// What a run is expected to need, from what runs like it used: the
    /// median for memory, the 90th percentile for disk and CPU. Like it means the same repository and agent; with fewer than
    /// three of those, the same repository; with fewer still, the defaults.
    pub async fn predict_need(&self, run: &Run) -> Result<Need> {
        let later_turn = self.checkout_exists(run).await?;
        self.predict_for(run.repo_id, run.agent_id, later_turn)
            .await
    }

    /// [`Engine::predict_need`] for a run on `repo` by `agent`; `later_turn`
    /// says the task's checkout already exists.
    async fn predict_for(&self, repo: Option<Uuid>, agent: Uuid, later_turn: bool) -> Result<Need> {
        let tiers: Vec<(Option<Uuid>, Option<Uuid>, &'static str)> = match repo {
            Some(repo) => vec![
                (Some(repo), Some(agent), "repository and agent"),
                (Some(repo), None, "repository"),
            ],
            None => vec![(None, Some(agent), "agent")],
        };
        let found = self.history_from(&tiers, false, false).await?;
        let (history, basis) = match &found {
            Some((history, basis)) => (history.as_slice(), *basis),
            None => (&[][..], "defaults"),
        };
        // Memory reads the runs given build room when there are enough of
        // them: a run that only read never asked, and would pull the figure
        // for a build down to what reading takes.
        let roomed = self.history_from(&tiers, false, true).await?;
        let (memory_bytes, floor_bytes, measured_cores) =
            memory_of(roomed.as_ref().map_or(history, |(roomed, _)| roomed));
        let cpu: Vec<f64> = history.iter().map(|m| m.1.max(0.0)).collect();
        let disk: Vec<u64> = history.iter().map(|m| m.2.max(0) as u64).collect();

        let disk_bytes = if repo.is_none() {
            percentile(&disk, CAUTIOUS).unwrap_or(REPO_LESS_DISK)
        } else if later_turn {
            // A later turn adds to a checkout that is already there, so only
            // what later turns added says anything about it.
            match self.history_from(&tiers, true, false).await? {
                Some((later, _)) => {
                    let growth: Vec<u64> = later.iter().map(|m| m.2.max(0) as u64).collect();
                    percentile(&growth, CAUTIOUS).unwrap_or(LATER_TURN_DISK)
                }
                None => LATER_TURN_DISK,
            }
        } else {
            percentile(&disk, CAUTIOUS).unwrap_or(DEFAULT_DISK)
        };
        Ok(Need {
            // Never zero: a run always takes some memory, so a runner whose
            // live runs reserved all the room fits nothing more beside them.
            memory_bytes: memory_bytes.max(1),
            disk_bytes,
            cpu_cores: percentile(&cpu, CAUTIOUS).unwrap_or(DEFAULT_CPU),
            basis,
            floor_bytes,
            measured_cores,
            max_cores: None,
            rank: None,
            light: false,
        })
    }

    /// The prediction for `run`, or the defaults when its history cannot be
    /// read: one bad row must not stop every claim.
    pub(super) async fn predict_or_default(&self, run: &Run) -> Need {
        match self.predict_need(run).await {
            Ok(need) => need,
            Err(error) => {
                tracing::warn!(run_id = %run.id, %error, "could not predict a run's need; assuming the defaults");
                default_need(run.repo_id.is_none(), false)
            }
        }
    }
}
