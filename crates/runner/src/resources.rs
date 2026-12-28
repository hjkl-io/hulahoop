//! What a run takes from the host, and how much room the host has left.
//!
//! The runner samples each run on every heartbeat: the memory all of its
//! processes hold together, and the CPU time they spent. A run is everything
//! its agent started, not the agent's process group alone: both harnesses put
//! the commands they run in groups of their own, and a build's compilers are
//! where the memory goes. When the
//! run is over it reports the peak memory, the average cores it kept busy and
//! how much its checkout grew, and the server predicts the next run's need
//! from those. Before each claim the runner works out the room it has for one
//! more run, keeping a reserve for the host and what its live runs are still
//! expected to take.
//!
//! Linux reads `/proc`; macOS asks `ps`, `vm_stat`, `sysctl` and `df`. The
//! parsers are plain functions over text, so they are tested on fixtures.

mod envelope;
mod host;
mod meter;
mod parse;
mod processes;
mod room;
mod run_memory;

pub use envelope::{Need, Rank};
pub use host::{capacity, dir_size, disk_reserve, memory_reserve, probe_host, Host};
pub use meter::{LiveUse, Meter};
#[cfg(test)]
pub use parse::parse_ps_time;
pub use parse::{parse_df, parse_meminfo, parse_proc_stat, parse_ps, parse_vm_stat};
pub use processes::{all_processes, prefer_as_oom_victim, tree_of, CpuTracker};

const GIB: u64 = 1 << 30;

/// One process of a run's group, as one sample saw it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessUse {
    pub pid: i64,
    /// When the process started, in clock ticks since boot; zero when `ps`
    /// cannot say. A pid the system reused names another process.
    pub start: u64,
    pub ppid: i64,
    pub pgrp: i64,
    pub rss_bytes: u64,
    /// CPU seconds the process spent itself.
    pub own_cpu_secs: f64,
    /// CPU seconds of the children it has reaped; `ps` cannot tell, so zero there.
    pub children_cpu_secs: f64,
}

/// The marker a completion carries for measures taken over the whole tree.
pub const SCOPE_TREE: &str = "tree";

/// Why a run failed when the kernel killed its processes at its own limit.
pub fn out_of_memory(killed: u64) -> String {
    format!("out of memory: the kernel stopped {killed} of this run's processes at the run's memory limit")
}

#[cfg(test)]
#[path = "resources/tests/memory.rs"]
mod memory_tests;

#[cfg(test)]
#[path = "resources/tests/rank.rs"]
mod rank_tests;

#[cfg(test)]
#[path = "resources/tests/room.rs"]
mod room_tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "resources/tests/grandchild.rs"]
mod grandchild;

#[cfg(all(test, target_os = "linux"))]
#[path = "resources/tests/session.rs"]
mod session_tests;

#[cfg(test)]
mod tests;
