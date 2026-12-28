//! Runs share the host. Each run reports what it used, the next run's need is
//! predicted from that history, and a queued run starts only when the runner
//! says there is room for it. A run that does not fit waits with a reason a
//! person can read, and starts by itself once room frees up.

use crate::capacity::reason::Reason;
use crate::engine::Engine;
use crate::services::runs::{Measured, Resources};
use crate::services::RunService;
use anyhow::Result;
use async_graphql::SimpleObject;
use chrono::{DateTime, Utc};
use std::cmp::Ordering;
use uuid::Uuid;

mod claim;
pub mod light;
mod memory;
mod need;
mod predicted;
pub mod reason;
pub mod rooms;
mod standing;

use need::default_need;
pub use need::{admit, fit, short_of, Need, ShortOf};

const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;
/// What a run with too little history to go on is assumed to need: a build
/// and an agent harness, with room to spare rather than an optimistic guess.
const DEFAULT_MEMORY: u64 = 3 * GIB;
const DEFAULT_DISK: u64 = 4 * GIB;
const DEFAULT_CPU: f64 = 1.0;
/// A run with no repository works in an empty scratch directory.
const REPO_LESS_DISK: u64 = 512 * MIB;
/// A later turn reuses its task's checkout, so it only adds to it.
const LATER_TURN_DISK: u64 = GIB;
/// How many measured runs a prediction reads, newest first, and how few are
/// too few to mean anything.
const HISTORY: i64 = 20;
const MIN_HISTORY: usize = 3;
/// Memory is predicted from the typical run, not the near-worst. Runs of one
/// agent are of two kinds, the ones that build and the ones that only read,
/// and room set aside for the heaviest of them is room no other run may use
/// for a whole run's length, for a peak that lasts moments. A run that takes
/// more than predicted is the runner's to handle: it pauses builds when the
/// host runs short and holds each run to a hard limit.
const TYPICAL: f64 = 50.0;
/// Disk and CPU keep the cautious figure: a full disk fails every run on the
/// host, and CPU is shared out by the runner whatever is predicted.
const CAUTIOUS: f64 = 90.0;
/// A runner reports its capacity with every claim; an older report says
/// nothing about the host now.
const REPORT_FRESH_SECS: i64 = 30;

/// The room a runner has for one more run, after its own reserve and what
/// its live runs are still expected to take.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capacity {
    pub memory_bytes: u64,
    pub disk_bytes: u64,
    pub cpu_cores: f64,
    /// The runner's cap on live runs (`HULAHOOP_MAX_RUNS`) and how many it has.
    #[serde(default)]
    pub max_runs: Option<u32>,
    #[serde(default)]
    pub running: Option<u32>,
    /// The host is inside its memory reserve: no new run may start, not even
    /// on an idle runner. Kept apart from `memory_bytes`, which also reads zero
    /// when the runner's live runs have merely reserved all the room.
    #[serde(default)]
    pub pressure: bool,
    /// The room the runner would have with none of its runs live. A run that
    /// needs more than this never fits beside others, so it does not hold the
    /// queue for them; it starts when the runner is idle.
    #[serde(default)]
    pub idle_memory_bytes: Option<u64>,
    #[serde(default)]
    pub idle_disk_bytes: Option<u64>,
    /// The cores one more run would get: the runner splits its cores evenly
    /// among its runs. None from a runner that does not split them.
    #[serde(default)]
    pub share_cores: Option<f64>,
    /// How many of the runner's runs are paused because the host is short
    /// of memory.
    #[serde(default)]
    pub paused: Option<u32>,
    /// What the host reports free, and the reserve the runner keeps back from
    /// it. `memory_bytes` and `disk_bytes` are what is left after the reserve
    /// and what the live runs are still expected to take; these say why they
    /// read as they do.
    #[serde(default)]
    pub host_memory_bytes: Option<u64>,
    #[serde(default)]
    pub host_disk_bytes: Option<u64>,
    #[serde(default)]
    pub memory_reserve_bytes: Option<u64>,
    #[serde(default)]
    pub disk_reserve_bytes: Option<u64>,
    /// How many of the live runs hold their whole need: started with it, or
    /// given build room. None from a runner that does not say.
    #[serde(default)]
    pub heavy: Option<u32>,
}

impl Capacity {
    fn full(&self) -> Option<(u32, u32)> {
        match (self.max_runs, self.running) {
            (Some(max), Some(running)) if running >= max => Some((running, max)),
            _ => None,
        }
    }
}

/// The last capacity a runner sent, and when.
#[derive(Debug, Clone)]
pub(crate) struct Report {
    capacity: Capacity,
    at: DateTime<Utc>,
    /// What the first run in the queue was short of when it was last tried.
    short: Option<Short>,
}

/// What keeps the first queued run from starting, with the sentence its
/// task shows. The amount is the one that sentence names.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Short {
    of: ShortOf,
    bytes: u64,
    reason: String,
}

/// What the Tasks page shows about the host: how many runs are going and
/// waiting, and the room the runner last reported.
#[derive(Debug, Clone, SimpleObject)]
pub struct RunnerCapacity {
    pub running: i64,
    pub waiting: i64,
    pub free_memory_bytes: i64,
    pub free_disk_bytes: i64,
    pub free_cpu_cores: f64,
    pub max_runs: Option<i64>,
    /// Runs whose builds are paused until the host has memory again.
    pub paused: i64,
    pub reported_at: DateTime<Utc>,
    /// How much more room the first run in the queue needs before it can
    /// start, and of what: `memory` or `disk`. None when nothing waits, or
    /// when it waits for something other than room.
    pub short_bytes: Option<i64>,
    pub short_of: Option<String>,
    /// The sentence that run's task shows.
    pub short_reason: Option<String>,
}

/// The value at the given percentile, by the nearest-rank method: the
/// smallest value at least `p` percent of the sample is at or below.
pub fn percentile<T: PartialOrd + Copy>(values: &[T], p: f64) -> Option<T> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    Some(sorted[rank.clamp(1, sorted.len()) - 1])
}

/// Bytes the way the board writes them: decimal gigabytes, one decimal.
fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// One measured run: peak memory, average cores, checkout growth, its
/// largest process and the cores it was allowed.
type Measure = Measured;

impl Engine {
    /// Keeps what a runner reported, for the Tasks page. A runner with every
    /// slot taken, or a host short of memory, starts nothing, and every
    /// queued run is told so in one write. True when the runner can take a
    /// run now.
    pub async fn report_capacity(&self, capacity: &Capacity) -> Result<bool> {
        if let Ok(mut report) = self.runner_capacity.lock() {
            // What the queue was short of stays until this claim has tried
            // it again, so a reader between the two does not see it vanish.
            let short = report.take().and_then(|report| report.short);
            *report = Some(Report {
                capacity: *capacity,
                at: Utc::now(),
                short: short.filter(|_| capacity.full().is_none() && !capacity.pressure),
            });
        }
        let reason = match capacity.full() {
            Some((running, max)) => Reason::Slots { running, max },
            None if capacity.pressure => Reason::Pressure,
            None => return Ok(true),
        };
        RunService::new(&self.db)
            .set_wait_reason_for_all(&reason.sentence())
            .await?;
        Ok(false)
    }

    /// What the runner last reported, with the runs going and waiting now;
    /// none when no runner reported in the last thirty seconds.
    pub async fn runner_capacity(&self) -> Result<Option<RunnerCapacity>> {
        let report = self
            .runner_capacity
            .lock()
            .ok()
            .and_then(|report| report.clone());
        let Some(report) = report else {
            return Ok(None);
        };
        if (Utc::now() - report.at).num_seconds() > REPORT_FRESH_SECS {
            return Ok(None);
        }
        let (running, waiting) = RunService::new(&self.db).going_and_waiting().await?;
        let bytes = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
        Ok(Some(RunnerCapacity {
            running,
            waiting,
            free_memory_bytes: bytes(report.capacity.memory_bytes),
            free_disk_bytes: bytes(report.capacity.disk_bytes),
            free_cpu_cores: report.capacity.cpu_cores.max(0.0),
            max_runs: report.capacity.max_runs.map(i64::from),
            paused: report.capacity.paused.map_or(0, i64::from),
            reported_at: report.at,
            short_bytes: report.short.as_ref().map(|short| bytes(short.bytes)),
            short_of: report
                .short
                .as_ref()
                .map(|short| short.of.as_str().to_string()),
            short_reason: report.short.map(|short| short.reason),
        }))
    }

    /// Records what the runner measured of a finished run. Growth below zero
    /// (a turn that deleted more than it built) is stored as none.
    pub(crate) async fn record_resources(
        &self,
        run_id: Uuid,
        peak_memory_bytes: Option<i64>,
        cpu_cores: Option<f64>,
        disk_growth_bytes: Option<i64>,
        resource_scope: Option<&str>,
        (peak_process_bytes, cores_allowed): (Option<i64>, Option<f64>),
    ) -> Result<()> {
        if peak_memory_bytes.is_none() && cpu_cores.is_none() && disk_growth_bytes.is_none() {
            return Ok(());
        }
        RunService::new(&self.db)
            .record_resources(
                run_id,
                Resources {
                    peak_memory_bytes,
                    cpu_cores,
                    disk_growth_bytes,
                    resource_scope,
                    peak_process_bytes,
                    cores_allowed,
                },
            )
            .await
    }
}

#[cfg(test)]
mod tests;
