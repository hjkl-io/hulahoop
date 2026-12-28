//! One live run's meter: its need, what it has used so far and the measures
//! its completion carries.

use super::run_memory::is_memory_stop;
use super::{
    all_processes, dir_size, out_of_memory, tree_of, CpuTracker, Need, ProcessUse, SCOPE_TREE,
};
use crate::shares;
use crate::shares::RunGroup;
use nix::sys::signal;
use nix::sys::signal::Signal;
use nix::unistd::Pid;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time;
use std::time::Instant;

#[derive(Debug, Default)]
pub(super) struct Usage {
    peak_rss: u64,
    cpu: CpuTracker,
    first: Option<Instant>,
    last: Option<Instant>,
    disk_before: Option<u64>,
    disk_after: Option<u64>,
    /// The checkout the run grows, while it runs.
    disk_path: Option<PathBuf>,
    /// The run's processes as the last sample saw them, as (pid, start time).
    known: HashSet<(i64, u64)>,
    /// The process groups those processes are in.
    groups: Vec<i64>,
    /// The most memory one process of the run held: the least the run can
    /// work with however few jobs it runs at once.
    peak_process: u64,
    /// How many cores the run was allowed when its memory peaked.
    cores_at_peak: usize,
    /// The cores the run is confined to; empty before it was given a share.
    cores: Vec<usize>,
    /// The run's control group, on a host that gave the service its own.
    pub(super) group: Option<RunGroup>,
    /// Since when the run's builds are paused for memory.
    paused: Option<Instant>,
    /// The largest process of the last sample, as (pid, memory held).
    pub(super) largest: Option<(i64, u64)>,
}

/// One live run's need and what it has used so far, shared between the run
/// and the loop that decides whether another run fits beside it.
#[derive(Debug)]
pub struct Meter {
    /// The need the run was claimed with; read through `need()`.
    pub(super) first: Need,
    /// The build room the server granted a light run, once.
    pub(super) granted: OnceLock<Need>,
    /// Whether the agent's process lives: a light run's ceiling holds only then.
    pub(super) agent_live: AtomicBool,
    rss: AtomicU64,
    /// How much the run's checkout has grown so far, as last walked.
    grown: AtomicU64,
    usage: Mutex<Usage>,
    /// The group last sampled for the run: its agent, or the command that
    /// works for it now.
    lead: AtomicI64,
    /// The agent's own group, which is never paused: an agent that stops
    /// answering its model loses the turn.
    agent: AtomicI64,
    paused: AtomicBool,
}

/// Sends `signal` to each process group; one that is gone is passed over.
fn signal_groups(groups: &[i64], signal: Signal) {
    for group in groups {
        if *group > 1 {
            let _ = signal::killpg(Pid::from_raw(*group as i32), signal);
        }
    }
}

/// What one live run holds of the host now, and what it is expected to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveUse {
    pub need: Need,
    pub rss: u64,
    pub grown: u64,
}

impl Meter {
    pub fn new(need: Need) -> Arc<Meter> {
        Arc::new(Meter {
            first: need,
            granted: OnceLock::new(),
            agent_live: AtomicBool::new(false),
            rss: AtomicU64::new(0),
            grown: AtomicU64::new(0),
            usage: Mutex::new(Usage::default()),
            lead: AtomicI64::new(0),
            agent: AtomicI64::new(0),
            paused: AtomicBool::new(false),
        })
    }

    pub(super) fn usage(&self) -> MutexGuard<'_, Usage> {
        self.usage
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Samples everything the run started and folds it into the totals.
    ///
    /// The same pass keeps the run where it was put: any of its processes
    /// outside the run's control group joins it, every process is confined
    /// to the run's share of cores, and while the run is paused whatever it
    /// started since is paused too.
    pub fn sample(&self, pgid: i64) {
        self.lead.store(pgid, Ordering::Relaxed);
        let all = all_processes();
        let (mut known, in_group) = {
            let usage = self.usage();
            let in_group: HashSet<i64> = usage
                .group
                .as_ref()
                .map(|group| group.pids().into_iter().collect())
                .unwrap_or_default();
            (usage.known.clone(), in_group)
        };
        // What the kernel lists in the run's group is the run's, whoever its
        // parent is now.
        known.extend(
            all.iter()
                .filter(|process| in_group.contains(&process.pid))
                .map(|process| (process.pid, process.start)),
        );
        let processes = tree_of(&all, pgid, &known);
        self.gather_strays(&processes, &in_group);
        self.observe(&processes, Instant::now());
        self.hold(&processes);
    }

    /// Samples again with the group last sampled, so a change of share or a
    /// pause reaches the run's processes now and not on its next heartbeat.
    pub fn refresh(&self) {
        let lead = self.lead.load(Ordering::Relaxed);
        if lead > 0 {
            self.sample(lead);
        }
    }

    /// Applies the run's share of cores and its pause to `processes`.
    fn hold(&self, processes: &[ProcessUse]) {
        let cores = self.usage().cores.clone();
        if !cores.is_empty() {
            let pids: Vec<i64> = processes.iter().map(|process| process.pid).collect();
            shares::confine(&pids, &cores);
        }
        if self.paused.load(Ordering::Relaxed) {
            signal_groups(&self.builds(), Signal::SIGSTOP);
        }
    }

    /// The groups of what the run started, without the agent's own.
    fn builds(&self) -> Vec<i64> {
        let agent = self.agent.load(Ordering::Relaxed);
        let mut groups = self.groups();
        groups.retain(|group| *group != agent);
        groups
    }

    /// `pgid` is the agent itself, which a pause leaves running.
    pub fn agent_is(&self, pgid: i64) {
        self.agent.store(pgid, Ordering::Relaxed);
    }

    /// The most cores the server allows the run, when it set a limit.
    pub fn max_cores(&self) -> Option<usize> {
        self.need().max_cores
    }

    /// Confines the run to `cores` from now on. Returns whether that changed.
    pub fn set_cores(&self, cores: &[usize]) -> bool {
        let mut usage = self.usage();
        if usage.cores == cores {
            return false;
        }
        usage.cores = cores.to_vec();
        true
    }

    /// Puts the run in a control group of its own.
    pub fn join(&self, group: RunGroup) {
        self.usage().group = Some(group);
    }

    /// Sets the run's memory limits, where it has a group to set them on.
    pub fn limit(&self, hard: u64, soft: Option<u64>) {
        if let Some(group) = &self.usage().group {
            group.limit(hard, soft);
        }
    }

    /// How many of the run's processes the kernel killed at its limit.
    pub fn oom_kills(&self) -> u64 {
        self.usage()
            .group
            .as_ref()
            .map_or(0, |group| group.oom_kills())
    }

    /// The run is over: whatever is left in its group is killed with it.
    pub fn close_group(&self) {
        let group = self.usage().group.take();
        if let Some(group) = group {
            group.close();
        }
    }

    /// Pauses what the run started so that older runs can finish. The agent
    /// itself goes on waiting for it.
    pub fn pause(&self) {
        if !self.paused.swap(true, Ordering::Relaxed) {
            self.usage().paused = Some(Instant::now());
            self.refresh();
            signal_groups(&self.builds(), Signal::SIGSTOP);
        }
    }

    /// Lets a paused run go on. Also called before it is stopped: a process
    /// that is paused does not hear the request to end.
    pub fn resume(&self) {
        if self.paused.swap(false, Ordering::Relaxed) {
            self.usage().paused = None;
            signal_groups(&self.groups(), Signal::SIGCONT);
        }
    }

    /// How long the run has been paused, when it is.
    pub fn paused_for(&self) -> Option<time::Duration> {
        self.usage().paused.map(|since| since.elapsed())
    }

    /// The process groups the run's processes were in when last sampled. The
    /// agent's own group is one of them; the commands it started are the rest.
    pub fn groups(&self) -> Vec<i64> {
        self.usage().groups.clone()
    }

    pub fn observe(&self, processes: &[ProcessUse], at: Instant) {
        let rss: u64 = processes.iter().map(|p| p.rss_bytes).sum();
        self.rss.store(rss, Ordering::Relaxed);
        let mut usage = self.usage();
        if rss > usage.peak_rss {
            usage.cores_at_peak = usage.cores.len();
        }
        usage.largest = processes
            .iter()
            .max_by_key(|p| p.rss_bytes)
            .map(|p| (p.pid, p.rss_bytes));
        let largest = usage.largest.map_or(0, |(_, rss)| rss);
        usage.peak_process = usage.peak_process.max(largest);
        usage.known = processes.iter().map(|p| (p.pid, p.start)).collect();
        let mut groups: Vec<i64> = processes.iter().map(|p| p.pgrp).collect();
        groups.sort_unstable();
        groups.dedup();
        usage.groups = groups;
        usage.peak_rss = usage.peak_rss.max(rss);
        usage.cpu.observe(processes);
        usage.first.get_or_insert(at);
        usage.last = Some(at);
    }

    /// The memory the run's processes hold now.
    pub fn rss(&self) -> u64 {
        self.rss.load(Ordering::Relaxed)
    }

    /// What the run holds now beside what it is expected to.
    pub fn live_use(&self) -> LiveUse {
        LiveUse {
            need: self.need(),
            rss: self.rss(),
            grown: self.grown.load(Ordering::Relaxed),
        }
    }

    /// The agent is gone; what it holds is nothing.
    pub fn stopped(&self) {
        self.rss.store(0, Ordering::Relaxed);
    }

    /// The run grows `path`, which held `before` bytes when it started; the
    /// growth is walked now and then while the run goes (`sample_disk`).
    pub fn watch_disk(&self, path: &Path, before: u64) {
        let mut usage = self.usage();
        usage.disk_before = Some(before);
        usage.disk_path = Some(path.to_path_buf());
    }

    /// Walks the watched checkout. Slow on a big one, so it runs on a thread
    /// of its own and only every minute or so.
    pub fn sample_disk(&self) {
        let (path, before) = {
            let usage = self.usage();
            match (&usage.disk_path, usage.disk_before) {
                (Some(path), Some(before)) => (path.clone(), before),
                _ => return,
            }
        };
        let grown = dir_size(&path).saturating_sub(before);
        self.grown.store(grown, Ordering::Relaxed);
    }

    pub fn disk_after(&self, bytes: u64) {
        self.usage().disk_after = Some(bytes);
    }

    /// The measures a completion carries; each is left out when unknown.
    pub fn report(&self) -> Value {
        let usage = self.usage();
        let mut report = serde_json::Map::new();
        if usage.first.is_some() {
            report.insert("peakMemoryBytes".into(), json!(usage.peak_rss));
            // The measures cover everything the run started, which is what
            // makes them fit to predict the next run from.
            report.insert("resourceScope".into(), json!(SCOPE_TREE));
            report.insert("peakProcessBytes".into(), json!(usage.peak_process));
            if usage.cores_at_peak > 0 {
                report.insert("coresAllowed".into(), json!(usage.cores_at_peak));
            }
        }
        if let (Some(first), Some(last)) = (usage.first, usage.last) {
            let wall = last.duration_since(first).as_secs_f64();
            if wall >= 0.01 {
                report.insert("cpuCores".into(), json!(usage.cpu.seconds() / wall));
            }
        }
        if let (Some(before), Some(after)) = (usage.disk_before, usage.disk_after) {
            report.insert(
                "diskGrowthBytes".into(),
                json!(after.saturating_sub(before)),
            );
        }
        Value::Object(report)
    }

    /// A completion body with this run's measures added.
    ///
    /// A failed run whose processes the kernel killed at the run's memory
    /// limit says so first: that is why it failed, whatever the agent made
    /// of a build that died under it. A run the memory guard stopped keeps
    /// that reason first instead (told by its `stop_kind`), since the server
    /// pins the first line as the note people read.
    pub fn attach(&self, mut body: Value) -> Value {
        let killed = self.oom_kills();
        if let (Some(body), Value::Object(report)) = (body.as_object_mut(), self.report()) {
            body.extend(report);
            if killed > 0 && body.get("status").and_then(Value::as_str) == Some("failed") {
                let was = body
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let error = if is_memory_stop(body.get("stop_kind")) {
                    format!("{was}\n{}", out_of_memory(killed))
                } else {
                    format!("{}\n{was}", out_of_memory(killed))
                };
                body.insert("error".into(), json!(error.trim_end()));
            }
        }
        body
    }
}
