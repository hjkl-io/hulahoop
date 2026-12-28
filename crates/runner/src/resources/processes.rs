//! The processes of a run: every process on the host, the tree a run
//! started, the CPU time it spent and the kernel's preference when memory
//! runs out.

use super::{parse_proc_stat, parse_ps, ProcessUse};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

fn getconf(name: &str) -> Option<u64> {
    let output = Command::new("getconf").arg(name).output().ok()?;
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

fn page_size() -> u64 {
    static PAGE: OnceLock<u64> = OnceLock::new();
    *PAGE.get_or_init(|| getconf("PAGESIZE").filter(|&size| size > 0).unwrap_or(4096))
}

fn ticks_per_sec() -> f64 {
    static TICKS: OnceLock<f64> = OnceLock::new();
    *TICKS.get_or_init(|| {
        getconf("CLK_TCK")
            .filter(|&ticks| ticks > 0)
            .map(|ticks| ticks as f64)
            .unwrap_or(100.0)
    })
}

/// How much likelier the kernel is to take one of a run's processes than the
/// runner or the server when the host runs out of memory. Children inherit it.
const RUN_OOM_SCORE: &str = "500";

/// Marks `pid`, and everything it starts from now on, as what the kernel should
/// kill first when memory runs out. A process may always raise its own score,
/// and a parent its child's; nothing here needs a privilege. Linux only: where
/// there is no such file this does nothing.
pub fn prefer_as_oom_victim(pid: u32) {
    let _ = fs::write(format!("/proc/{pid}/oom_score_adj"), RUN_OOM_SCORE);
}

/// Every process of the run whose agent leads the group `pgid`: the group
/// itself, every process in `known` that is still alive, and everything
/// descended from any of those. `known` is what earlier samples saw of the
/// run, as (pid, start time), so a process whose parent has since exited is
/// still counted although nothing above it links it to the agent any more.
pub fn tree_of(all: &[ProcessUse], pgid: i64, known: &HashSet<(i64, u64)>) -> Vec<ProcessUse> {
    if pgid <= 0 {
        return Vec::new();
    }
    let mut inside: HashSet<i64> = all
        .iter()
        .filter(|process| process.pgrp == pgid || known.contains(&(process.pid, process.start)))
        .map(|process| process.pid)
        .collect();
    // A child is listed after its parent only by chance, so pass over the
    // table until a pass adds nothing.
    loop {
        let before = inside.len();
        for process in all {
            if process.ppid > 1 && inside.contains(&process.ppid) {
                inside.insert(process.pid);
            }
        }
        if inside.len() == before {
            break;
        }
    }
    all.iter()
        .filter(|process| inside.contains(&process.pid))
        .copied()
        .collect()
}

/// Every process on the host, now.
pub fn all_processes() -> Vec<ProcessUse> {
    if let Ok(entries) = fs::read_dir("/proc") {
        let (page, ticks) = (page_size(), ticks_per_sec());
        let found: Vec<ProcessUse> = entries
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.bytes().all(|b| b.is_ascii_digit()))
            })
            .filter_map(|entry| fs::read_to_string(entry.path().join("stat")).ok())
            .filter_map(|line| parse_proc_stat(&line, page, ticks))
            .collect();
        if !found.is_empty() || Path::new("/proc/self/stat").exists() {
            return found;
        }
    }
    let Ok(output) = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,pgid=,rss=,time="])
        .output()
    else {
        return Vec::new();
    };
    parse_ps(&String::from_utf8_lossy(&output.stdout))
}

/// CPU seconds a process group spent, as far as samples can tell.
///
/// A process that exits between samples is gone from the next one. If an
/// ancestor of it is still in the group, that ancestor (or a parent it
/// reaped in turn) reaped it, and its time now shows in the ancestor's
/// children time, so it is dropped to avoid counting it twice; otherwise the
/// last time it was seen with is kept. A process is its pid and its start
/// time, so a pid the system handed out again starts from nothing.
#[derive(Debug, Default)]
pub struct CpuTracker {
    /// pid → what the last sample saw of it.
    live: HashMap<i64, Seen>,
    gone: f64,
}

#[derive(Debug, Clone, Copy)]
struct Seen {
    start: u64,
    ppid: i64,
    /// The most CPU seconds it was seen with.
    seconds: f64,
}

impl CpuTracker {
    pub fn observe(&mut self, processes: &[ProcessUse]) {
        let now: HashMap<i64, &ProcessUse> = processes.iter().map(|p| (p.pid, p)).collect();
        let still = |pid: i64, start: u64| now.get(&pid).is_some_and(|p| p.start == start);
        for (pid, seen) in &self.live {
            if still(*pid, seen.start) {
                continue;
            }
            // Up the tree as the last sample knew it, through ancestors that
            // are gone too, to one still here: that one has the time.
            let mut ancestor = seen.ppid;
            let mut reaped = false;
            for _ in 0..self.live.len() {
                if let Some(parent) = self.live.get(&ancestor) {
                    if still(ancestor, parent.start) {
                        reaped = true;
                        break;
                    }
                    ancestor = parent.ppid;
                } else {
                    break;
                }
            }
            if !reaped {
                self.gone += seen.seconds;
            }
        }
        let mut live = HashMap::with_capacity(processes.len());
        for process in processes {
            let now = process.own_cpu_secs + process.children_cpu_secs;
            let before = self
                .live
                .get(&process.pid)
                .filter(|seen| seen.start == process.start)
                .map(|seen| seen.seconds)
                .unwrap_or(0.0);
            live.insert(
                process.pid,
                Seen {
                    start: process.start,
                    ppid: process.ppid,
                    seconds: now.max(before),
                },
            );
        }
        self.live = live;
    }

    pub fn seconds(&self) -> f64 {
        self.gone + self.live.values().map(|seen| seen.seconds).sum::<f64>()
    }
}
