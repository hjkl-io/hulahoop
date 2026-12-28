//! What a claim says of a run: where it ranks and what it is expected to take.

use super::GIB;
use serde_json::Value;

/// Where a run ranked when the server claimed it for this runner; lower is
/// better. Fields compare in order, so the derived order is the ranking: the
/// earliest milestone date, the priority, the piece of work's place in the
/// line, then the task closest to done. When the host is short, the run last
/// in the line gives way first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rank {
    /// Days since 1970-01-01 of the milestone's date; `u32::MAX` for none.
    pub due_day: u32,
    pub priority: u8,
    /// When the run's piece of work entered the line.
    pub queued_ms: i64,
    pub tier: u8,
    /// 0 when the task's family is underway, 1 when not.
    pub family: u8,
}

impl Rank {
    /// What a claim from an older server says: all runs rank alike, so they
    /// keep the oldest-first order they were given in.
    pub const UNRANKED: Rank = Rank {
        due_day: u32::MAX,
        priority: 0,
        queued_ms: 0,
        tier: 0,
        family: 0,
    };

    fn from_envelope(rank: &Value) -> Rank {
        let (Some(tier), Some(priority), Some(queued_ms)) = (
            rank["tier"].as_u64(),
            rank["priority"].as_u64(),
            rank["queuedAtMs"].as_i64(),
        ) else {
            return Rank::UNRANKED;
        };
        Rank {
            due_day: rank["dueDay"]
                .as_u64()
                .map_or(u32::MAX, |day| day.min(u64::from(u32::MAX)) as u32),
            priority: priority.min(u64::from(u8::MAX)) as u8,
            queued_ms,
            tier: tier.min(u64::from(u8::MAX)) as u8,
            // An older server does not send it: no family counts as underway.
            family: rank["family"]
                .as_u64()
                .map_or(1, |family| family.min(1) as u8),
        }
    }
}

/// What the server expects a run to take while it runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Need {
    pub memory_bytes: u64,
    pub disk_bytes: u64,
    pub cpu_cores: f64,
    /// The most cores the run may have: more and its memory would not fit
    /// the host. None when the server set no limit.
    pub max_cores: Option<usize>,
    pub rank: Rank,
    /// The run starts light: `memory_bytes` is its allowance until it is
    /// granted build room.
    pub light: bool,
}

impl Need {
    /// What an older server that predicts nothing is assumed to mean: the
    /// same defaults the server uses for a run with no history.
    pub const DEFAULT: Need = Need {
        memory_bytes: 3 * GIB,
        disk_bytes: 4 * GIB,
        cpu_cores: 1.0,
        max_cores: None,
        rank: Rank::UNRANKED,
        light: false,
    };

    /// The `need` of a claim envelope; the defaults when the server sent none.
    pub fn from_envelope(need: &Value) -> Need {
        if !need.is_object() {
            return Need::DEFAULT;
        }
        Need {
            memory_bytes: need["memoryBytes"]
                .as_u64()
                .unwrap_or(Need::DEFAULT.memory_bytes),
            disk_bytes: need["diskBytes"]
                .as_u64()
                .unwrap_or(Need::DEFAULT.disk_bytes),
            cpu_cores: need["cpuCores"].as_f64().unwrap_or(Need::DEFAULT.cpu_cores),
            max_cores: need["maxCores"]
                .as_u64()
                .filter(|cores| *cores > 0)
                .map(|cores| cores as usize),
            rank: Rank::from_envelope(&need["rank"]),
            light: need["light"].as_bool().unwrap_or(false),
        }
    }
}
