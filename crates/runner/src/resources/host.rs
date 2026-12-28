//! What the host has and keeps for itself, and the room that leaves for one
//! more run.

use super::{parse_df, parse_meminfo, parse_vm_stat, LiveUse, GIB};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;

/// What the host has, as probed now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Host {
    pub memory_total: u64,
    pub memory_available: u64,
    pub disk_total: u64,
    pub disk_available: u64,
    pub cores: f64,
}

fn memory() -> Option<(u64, u64)> {
    if let Ok(text) = fs::read_to_string("/proc/meminfo") {
        return parse_meminfo(&text);
    }
    let vm_stat = Command::new("vm_stat").output().ok()?;
    let available = parse_vm_stat(&String::from_utf8_lossy(&vm_stat.stdout))?;
    let total = Command::new("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()
        .and_then(|output| String::from_utf8_lossy(&output.stdout).trim().parse().ok())?;
    Some((total, available))
}

fn disk(dir: &Path) -> Option<(u64, u64)> {
    let output = Command::new("df").arg("-Pk").arg(dir).output().ok()?;
    parse_df(&String::from_utf8_lossy(&output.stdout))
}

/// Memory, disk under `data_dir`, and cores; none when the host cannot say.
pub fn probe_host(data_dir: &Path) -> Option<Host> {
    let (memory_total, memory_available) = memory()?;
    let (disk_total, disk_available) = disk(data_dir)?;
    let cores = thread::available_parallelism()
        .map(|n| n.get() as f64)
        .unwrap_or(1.0);
    Some(Host {
        memory_total,
        memory_available,
        disk_total,
        disk_available,
        cores,
    })
}

/// What the host keeps for itself: 15% of memory (at least 1 GiB) and 10%
/// of the disk, between 5 and 10 GiB. A run never gets these. The disk share
/// is capped because 10% of a large disk is more than a host needs to keep
/// working, and on a mostly full one it left no room for a second run.
pub fn memory_reserve(host: &Host) -> u64 {
    (host.memory_total / 100 * 15).max(GIB)
}

pub fn disk_reserve(host: &Host) -> u64 {
    (host.disk_total / 10).clamp(5 * GIB, 10 * GIB)
}

/// The room for one more run, as the claim request carries it.
///
/// Memory: what is available, less the reserve, less what each live run is
/// still expected to grow into (its need beyond what it holds now). A host
/// already inside its reserve is under pressure, and says so: it takes no
/// new run at all. Disk: what is free, less the reserve, less what each live
/// run is still expected to write (its need beyond what its checkout grew
/// already, which `df` counts as used). Cores: the logical cores less each
/// live run's need. The idle room is what the runner would have with none of
/// its runs live, so the server can tell a run that fits only an idle runner.
pub fn capacity(host: &Host, live: &[LiveUse], max_runs: usize) -> Value {
    let memory_reserve = memory_reserve(host);
    let disk_reserve = disk_reserve(host);
    let memory = host
        .memory_available
        .saturating_sub(memory_reserve)
        .saturating_sub(
            live.iter()
                .map(|run| run.need.memory_bytes.saturating_sub(run.rss))
                .sum(),
        );
    let disk = host
        .disk_available
        .saturating_sub(disk_reserve)
        .saturating_sub(
            live.iter()
                .map(|run| run.need.disk_bytes.saturating_sub(run.grown))
                .sum(),
        );
    let cpu = host.cores - live.iter().map(|run| run.need.cpu_cores).sum::<f64>();
    let idle_memory = host
        .memory_available
        .saturating_add(live.iter().map(|run| run.rss).sum())
        .saturating_sub(memory_reserve);
    let idle_disk = host
        .disk_available
        .saturating_add(live.iter().map(|run| run.grown).sum())
        .saturating_sub(disk_reserve);
    json!({
        "memoryBytes": memory,
        "diskBytes": disk,
        "cpuCores": cpu,
        "maxRuns": max_runs,
        "running": live.len(),
        "heavy": live.iter().filter(|run| !run.need.light).count(),
        "pressure": host.memory_available < memory_reserve,
        "idleMemoryBytes": idle_memory,
        "idleDiskBytes": idle_disk,
        "hostMemoryBytes": host.memory_available,
        "hostDiskBytes": host.disk_available,
        "memoryReserveBytes": memory_reserve,
        "diskReserveBytes": disk_reserve,
    })
}

/// The size of everything under `path`, symlinks counted as themselves and
/// never followed; zero for a path that is not there.
pub fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0;
    for entry in entries.flatten() {
        // `DirEntry::metadata` does not follow a symlink, so a link out of the
        // checkout costs its own few bytes, not its target's size.
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_dir() {
            total += dir_size(&entry.path());
        } else {
            total += metadata.len();
        }
    }
    total
}
