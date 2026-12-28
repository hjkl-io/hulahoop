//! What a run needs from the host: the need itself, how it is fitted to the
//! cores a runner would give it, and whether it may start.

use super::reason::{Cores, Reason};
use super::{Capacity, DEFAULT_CPU, DEFAULT_DISK, DEFAULT_MEMORY, LATER_TURN_DISK, REPO_LESS_DISK};
use crate::rank::Rank;

/// What a run is expected to take from the host while it runs.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Need {
    pub memory_bytes: u64,
    pub disk_bytes: u64,
    pub cpu_cores: f64,
    /// Which history the numbers came from, for logs and tests.
    #[serde(skip)]
    pub basis: &'static str,
    /// The least memory the run works with however few cores it has: the
    /// largest single process runs like it had.
    #[serde(skip)]
    pub floor_bytes: u64,
    /// How many cores the runs behind `memory_bytes` were allowed; none when
    /// they did not say.
    #[serde(skip)]
    pub measured_cores: Option<f64>,
    /// The most cores the run may have, when its memory at more would not
    /// fit the host. The runner keeps the run to it for as long as it runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_cores: Option<u32>,
    /// Where the run ranked when it was claimed, for the runner to decide
    /// which run gives way when the host is short. None for a run claimed
    /// without ranking (an older runner).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<Rank>,
    /// The run starts light: it reserves [`light::LIGHT_MEMORY`], which is
    /// `memory_bytes`, until it is given build room.
    #[serde(skip_serializing_if = "is_false")]
    pub light: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

impl Need {
    /// The need raised to a memory floor a failed run left: both what the
    /// run is admitted with and the least it works with.
    pub fn at_least(mut self, floor: Option<i64>) -> Need {
        let floor = floor.map_or(0, |bytes| bytes.max(0) as u64);
        self.memory_bytes = self.memory_bytes.max(floor);
        self.floor_bytes = self.floor_bytes.max(floor);
        self
    }

    /// The need of a run that may use `share` cores. Runs split the cores,
    /// and a build's memory follows the jobs it runs at once, so the memory
    /// measured at one share is scaled to the other: what lies above the
    /// floor grows and shrinks with the cores, the floor does not. A runner
    /// that does not split cores, or a history that did not say what it was
    /// measured with, leaves the need as it is.
    pub fn for_share(mut self, share: Option<f64>) -> Need {
        let (Some(share), Some(measured)) = (share, self.measured_cores) else {
            return self;
        };
        if measured < 1.0 || !share.is_finite() {
            return self;
        }
        let floor = self.floor_bytes.min(self.memory_bytes);
        let above = (self.memory_bytes - floor) as f64 * share.max(1.0) / measured;
        self.memory_bytes = floor.saturating_add(above as u64).max(1);
        self
    }

    /// The most whole cores, up to `widest`, at which the run's memory fits
    /// `room`. None when it does not fit even on one, or when the history
    /// does not say how its memory follows its cores.
    fn widest_fit(&self, room: u64, widest: u32) -> Option<u32> {
        self.measured_cores?;
        (1..=widest.max(1))
            .rev()
            .find(|cores| self.for_share(Some(f64::from(*cores))).memory_bytes <= room)
    }
}

/// The need of a run as this runner would start it now, and why it should
/// wait instead when it would start too narrow.
///
/// A build takes memory by the jobs it runs at once, and it runs one per core
/// it can see. So a run whose memory at its full share of the cores does not
/// fit is given fewer cores instead of being started to run the host out:
///
/// - Alone on the runner it may have as many cores as fit the room an idle
///   runner has, and at least one.
/// - Beside other runs it may have as many as fit the room left now. With
///   less than half its even share, it waits: two runs squeezed that far
///   finish later than one after the other.
///
/// A run narrowed by the room left now stays that narrow. One that fits its
/// share now may widen when the others end, up to what fits an idle runner.
pub fn fit(need: Need, capacity: &Capacity, live_on_runner: u32) -> (Need, Option<Reason>) {
    let Some(share) = capacity.share_cores.filter(|share| share.is_finite()) else {
        return (need, None);
    };
    if need.measured_cores.is_none() {
        return (need.for_share(Some(share)), None);
    }
    let (every, alone, even) = shares(&need, capacity, share, live_on_runner);
    let room = if live_on_runner == 0 {
        capacity.idle_memory_bytes.unwrap_or(capacity.memory_bytes)
    } else {
        capacity.memory_bytes
    };
    let now = need.widest_fit(room, even);
    let cores = now.unwrap_or(1);
    let mut fitted = need.for_share(Some(f64::from(cores)));
    // Narrowed by what is free now, it keeps that; otherwise the most an
    // idle runner has room for, which is no limit when that is every core.
    fitted.max_cores = if cores < even {
        Some(cores)
    } else {
        alone.filter(|alone| *alone < every)
    };
    let narrow = (live_on_runner > 0 && now.is_some() && cores * 2 < even).then(|| {
        let start = even.div_ceil(2);
        Reason::Memory {
            needs: need.for_share(Some(f64::from(start))).memory_bytes,
            left: capacity.memory_bytes,
            reserve: capacity.memory_reserve_bytes,
            host_free: capacity.host_memory_bytes,
            cores: Some(Cores {
                start,
                share: even,
                room: cores,
            }),
        }
    });
    (fitted, narrow)
}

/// Every core of the runner, the most of them the run's memory fits on an
/// idle runner, and its even share of them beside the live runs.
fn shares(
    need: &Need,
    capacity: &Capacity,
    share: f64,
    live_on_runner: u32,
) -> (u32, Option<u32>, u32) {
    let every = (share * f64::from(live_on_runner + 1)).round().max(1.0) as u32;
    let alone = capacity
        .idle_memory_bytes
        .map(|room| need.widest_fit(room, every).unwrap_or(1));
    let even = (share.floor().max(1.0) as u32).min(alone.unwrap_or(u32::MAX));
    (every, alone, even)
}

/// What a waiting run is short of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortOf {
    Memory,
    Disk,
}

impl ShortOf {
    pub fn as_str(self) -> &'static str {
        match self {
            ShortOf::Memory => "memory",
            ShortOf::Disk => "disk",
        }
    }
}

/// How much more room the runner would have to have for `need` to start
/// beside its live runs: memory first, then disk. The memory is what the run
/// takes on the fewest cores [`fit`] would start it on, half its even share,
/// so the figure is the least that lets it go. None when it waits for
/// something else: a free slot, a host inside its reserve, another run.
pub fn short_of(need: Need, capacity: &Capacity, live_on_runner: u32) -> Option<(ShortOf, u64)> {
    if live_on_runner == 0 || capacity.full().is_some() || capacity.pressure {
        return None;
    }
    let least = match capacity.share_cores.filter(|share| share.is_finite()) {
        Some(share) if need.measured_cores.is_some() => {
            let (_, _, even) = shares(&need, capacity, share, live_on_runner);
            need.for_share(Some(f64::from(even.div_ceil(2))))
                .memory_bytes
        }
        share => need.for_share(share).memory_bytes,
    };
    if least > capacity.memory_bytes {
        return Some((ShortOf::Memory, least - capacity.memory_bytes));
    }
    (need.disk_bytes > capacity.disk_bytes)
        .then(|| (ShortOf::Disk, need.disk_bytes - capacity.disk_bytes))
}

/// Whether a run with this need may start now, and if not, why not in words
/// a person reads. A host inside its memory reserve takes nothing new. A
/// runner with nothing live takes the run whatever its need: that is how the
/// loop worked before runs shared the host, so a small host, a nearly full
/// disk, or a prediction bigger than the host's room still makes progress one
/// run at a time instead of never starting anything. Beside live runs,
/// memory, disk and CPU must all fit.
pub fn admit(need: &Need, capacity: &Capacity, live_on_runner: u32) -> Result<(), Reason> {
    if let Some((running, max)) = capacity.full() {
        return Err(Reason::Slots { running, max });
    }
    if capacity.pressure {
        return Err(Reason::Pressure);
    }
    if live_on_runner == 0 {
        return Ok(());
    }
    if need.memory_bytes > capacity.memory_bytes {
        return Err(Reason::Memory {
            needs: need.memory_bytes,
            left: capacity.memory_bytes,
            reserve: capacity.memory_reserve_bytes,
            host_free: capacity.host_memory_bytes,
            cores: None,
        });
    }
    if need.disk_bytes > capacity.disk_bytes {
        return Err(Reason::Disk {
            needs: need.disk_bytes,
            left: capacity.disk_bytes,
            reserve: capacity.disk_reserve_bytes,
            host_free: capacity.host_disk_bytes,
        });
    }
    // A runner that splits its cores has a share for every run it takes; one
    // more run only has to leave each a whole core.
    if let Some(share) = capacity.share_cores {
        return if share < 1.0 {
            Err(Reason::EveryCore)
        } else {
            Ok(())
        };
    }
    if need.cpu_cores > capacity.cpu_cores {
        return Err(Reason::Cpu {
            needs: need.cpu_cores,
            free: capacity.cpu_cores,
        });
    }
    Ok(())
}

/// What a run is assumed to need when its history cannot be read.
pub(super) fn default_need(repo_less: bool, later_turn: bool) -> Need {
    Need {
        memory_bytes: DEFAULT_MEMORY,
        disk_bytes: if repo_less {
            REPO_LESS_DISK
        } else if later_turn {
            LATER_TURN_DISK
        } else {
            DEFAULT_DISK
        },
        cpu_cores: DEFAULT_CPU,
        basis: "defaults",
        floor_bytes: 0,
        measured_cores: None,
        max_cores: None,
        rank: None,
        light: false,
    }
}
