//! Business rules: every mutation and every runner callback lands here, so the
//! state machine and the gate live in one place.

use crate::connectors::{Credential, Secrets};
use crate::db::{kill_process_group, sha256_hex, Db};
use crate::github::StoredApp;
use crate::model::ConnectorRow;
use crate::model::*;
use crate::push;
pub use crate::services::runs::TurnResult;
use crate::services::RunService;
use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Utc};
use hulahoop_core::{contract, diff};
use hulahoop_core::{IssueEvent, IssueStatus, RunFlag, RunStatus, StopKind};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

mod abandon;
mod answer_route;
mod comment_resume;
mod completion;
mod connectors;
mod diff_size;
mod empty_repo;
mod event_archive;
mod failed_turn;
mod fetch_history;
mod first_words;
mod gate;
mod housekeeping;
mod issues;
mod login_sync;
mod lumi_questions;
mod next_agent;
mod notes;
mod null_default;
mod onboarding;
mod pi_key;
mod ready;
mod returns;
mod rooms;
mod run_metrics;
mod runner_api;
mod runs;
mod send_on;
mod stop_kind;
mod tool_folders;
mod turn_line;
mod turn_reading;
mod update_hold;

pub(crate) use answer_route::AnswerReading;
pub use comment_resume::CommentResumed;
use completion::adapter_failure;
#[cfg(test)]
pub(crate) use completion::record_turn_result;
pub use completion::RunCompletion;
use notes::{cap_excluded_note, failed_github_job_comment, missing_permission_note, waiting_note};
pub use rooms::RoomState;
#[cfg(test)]
pub(crate) use run_metrics::qualified_model;
#[cfg(test)]
use run_metrics::{
    estimate, spent_metrics, spent_tokens, ESTIMATE_FROM_TOKENS, ESTIMATE_WITHOUT_CACHE,
};
use run_metrics::{opencode_models_url, persist_run_metrics, PeakHours};
pub use send_on::SendOnOffer;
pub use turn_reading::StoppedTurn;
pub use update_hold::{Active, UpdateStatus};

use crate::capacity::Report;
use crate::decision;
use crate::decision::{Listed, TIMEOUT};
use crate::github;
use crate::hub::Hubs;
use crate::issue_sync::IssueSyncSignal;
use crate::pulls::{GithubCache, SyncSignal};
use crate::signin::Registry;
pub(crate) use failed_turn::Ended;
use hulahoop_core::release;
pub use login_sync::LoginSync;
pub use pi_key::MissingProviderKey;
use std::env;
use std::path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time;
use std::time::{Duration, Instant};
use tokio::sync;
use tokio::sync::broadcast;
use tokio::sync::broadcast::Sender;
use tokio::sync::Mutex as AsyncMutex;
use tokio::sync::{Notify, RwLock};

/// A cleanup of a task that takes no more turns: merged, closed or cancelled.
pub const CLEANUP_FINISHED: &str = "finished";
/// A cleanup of the checkout a task left behind when it changed project.
pub const CLEANUP_MOVED: &str = "moved";
/// How long a cleanup waits after a run of its task was cancelled. The runner
/// learns of the cancel only when the agent dies, and still formats, diffs and
/// reports in the checkout after that.
pub(crate) const CLEANUP_AFTER_CANCEL_SECS: i64 = 5 * 60;

/// The priority ladder, highest first. A fixed set, so a board can sort by it
/// and a filter can name every value.
pub const PRIORITIES: [&str; 4] = ["urgent", "high", "medium", "low"];

/// The description a repository starts from: the code host's when it says
/// something, else the README's first line, as one line; "" when neither does.
pub fn description_seed(host: Option<&str>, readme: Option<&str>) -> String {
    let host = contract::one_line(host.unwrap_or_default());
    if host.is_empty() {
        contract::one_line(readme.unwrap_or_default())
    } else {
        host
    }
}

/// Read a priority someone typed. Absent means `medium`; `med` is how people
/// shorten it. Anything off the ladder is refused by name rather than stored,
/// because a priority nobody can sort by is noise on the board.
pub fn priority(value: Option<&str>) -> Result<&'static str> {
    let Some(value) = value.map(|v| v.trim().to_ascii_lowercase()) else {
        return Ok("medium");
    };
    let value = if value == "med" {
        "medium".into()
    } else {
        value
    };
    PRIORITIES
        .iter()
        .find(|known| **known == value)
        .copied()
        .ok_or_else(|| {
            anyhow!(
                "priority must be one of {}, not {value:?}",
                PRIORITIES.join(", ")
            )
        })
}

/// Read a due date. Blank clears it; anything else must be a calendar day in
/// `YYYY-MM-DD`, the one format every client and every sort agrees on.
pub fn due_date(value: &str) -> Result<Option<String>> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map(|date| Some(date.format("%Y-%m-%d").to_string()))
        .map_err(|_| anyhow!("a due date is a calendar day like 2026-03-31, not {value:?}"))
}

pub struct Engine {
    pub db: Db,
    /// The GitHub API base this server talks to. Read from the environment once,
    /// and a field so a test can point one engine at its own fake GitHub without
    /// racing other tests over a process-wide variable.
    pub github_api: String,
    /// The kinds of hub a repository can be on, by name.
    pub hubs: Hubs,
    /// Where the decision model's API lives; a field for the same reason.
    pub decision_api: String,
    /// How long the decision model has to answer.
    pub decision_timeout: time::Duration,
    /// Where OpenCode Go publishes its models and their prices; empty reads
    /// nothing. A field so a test can point one engine at its own copy.
    pub opencode_models_url: String,
    /// The peak hours read from there, by model id, and when they were read.
    opencode_peaks: sync::Mutex<PeakHours>,
    /// Where OpenCode Go answers decision requests.
    pub opencode_decision_api: String,
    /// OpenCode Go's decision models as last listed, and when.
    pub(crate) opencode_decisions: sync::Mutex<Option<(Instant, Vec<Listed>)>>,
    /// The id of every run whose diff changed or that ended, for whoever is
    /// watching a run live; they read the diff itself from disk.
    pub(crate) diffs: Sender<Uuid>,
    /// Wakes the pull request sync early, and names the repositories it should
    /// look at when it does.
    pub(crate) pull_sync: SyncSignal,
    /// Wakes the issue poll early, and keeps its rounds apart.
    pub(crate) issue_sync: IssueSyncSignal,
    /// Installation tokens and rate limits, kept between calls to GitHub.
    pub(crate) github_cache: GithubCache,
    /// Held for the whole of a publish, so two presses make one tag.
    pub(crate) publishing: AsyncMutex<()>,
    /// The Pi binary a sign-in and the model list run: `HULAHOOP_PI_BIN`, else
    /// `pi` on `PATH`. A field so a test can hand one engine a fake Pi.
    pub pi_bin: PathBuf,
    /// The Claude Code binary the model list asks: `claude` on `PATH`. A field
    /// so a test can hand one engine a fake.
    pub claude_bin: PathBuf,
    /// OAuth sign-ins in progress, by id.
    pub signins: Registry,
    /// One lock per stored connector row, held while a login about to expire
    /// of an entry with `renewed_at_claim` is refreshed, so two claims never
    /// spend the same refresh token.
    refresh_locks: Mutex<HashMap<Uuid, Arc<sync::Mutex<()>>>>,
    /// The capacity a runner sent with its last claim, for the Tasks page.
    pub(crate) runner_capacity: Mutex<Option<Report>>,
    /// Whether agents run inside the runner's sandbox. Process-level on purpose:
    /// it is set by `--agent-sandbox` / `HULAHOOP_AGENT_SANDBOX`, never over
    /// GraphQL, because the owner token is what a breakout would steal.
    pub agent_sandbox: bool,
    /// Runs whose events could not be archived (their folder cannot be
    /// written), skipped for the life of the process so they hold up nobody.
    archive_skips: Mutex<HashSet<Uuid>>,
    /// The release this server runs as, for an update to compare. A field so
    /// a test can name one.
    pub release: Option<String>,
    /// When the hold an update took on the queue ends. A claim holds the read
    /// side for its whole length and the hold takes the write side, so no run
    /// starts between the look at what is active and the hold.
    pub(crate) update_hold: RwLock<Option<DateTime<Utc>>>,
    /// Wakes every `ask_for_build_room` call that waits, when a claim grants
    /// room or a run ends; each reads its own run again.
    pub(crate) room_granted: Notify,
    /// The push relay's address; empty sends nothing. A field so a test can
    /// point one engine at its own fake relay.
    pub push_relay: String,
    /// What the push watcher saw at its last look at each workspace.
    pub(crate) push: push::State,
}

/// A stored OAuth login of an entry with `renewed_at_claim`, closer than this to
/// expiring, is refreshed before a run is handed it, so the harness never
/// refreshes a token another run shares.
const REFRESH_AHEAD_MS: i64 = 30 * 60 * 1000;
/// How long a central refresh may take before the run goes ahead without it.
const REFRESH_TIMEOUT: time::Duration = Duration::from_secs(60);

/// Now, in milliseconds since the epoch: the unit OAuth logins expire in.
fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

/// The Pi binary to run: `HULAHOOP_PI_BIN` when set, so a developer or a test
/// can stand one in, else `pi` from `PATH`.
pub fn pi_bin() -> PathBuf {
    env::var_os("HULAHOOP_PI_BIN")
        .filter(|bin| !bin.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("pi"))
}

impl Engine {
    pub fn new(db: Db) -> Self {
        let (diffs, _) = broadcast::channel(256);
        Self {
            db,
            github_api: hulahoop_core::github_api(),
            hubs: Hubs::default(),
            decision_api: decision::api_base(),
            decision_timeout: TIMEOUT,
            opencode_models_url: opencode_models_url(),
            opencode_peaks: AsyncMutex::default(),
            opencode_decision_api: decision::opencode_api_base(),
            opencode_decisions: AsyncMutex::default(),
            diffs,
            pull_sync: SyncSignal::default(),
            issue_sync: IssueSyncSignal::default(),
            github_cache: GithubCache::default(),
            publishing: AsyncMutex::default(),
            pi_bin: pi_bin(),
            claude_bin: PathBuf::from("claude"),
            signins: Registry::default(),
            refresh_locks: Mutex::default(),
            runner_capacity: Mutex::default(),
            agent_sandbox: true,
            archive_skips: Mutex::default(),
            release: release::version(),
            update_hold: RwLock::default(),
            room_granted: Notify::new(),
            push_relay: push::relay_address(),
            push: push::State::default(),
        }
    }

    /// What a spec tells the runner about the sandbox: `"on"` or `"off"`.
    pub fn sandbox_mode(&self) -> &'static str {
        if self.agent_sandbox {
            "on"
        } else {
            "off"
        }
    }
}

/// Where the cap's count starts: the last human override, or the beginning.
fn cap_cleared_since(issue: &Issue) -> String {
    issue
        .run_cap_cleared_at
        .map(|t| t.to_rfc3339())
        .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string())
}

/// Twelve characters of a revision, which is what a human reads in a comment.
/// The prompt files are embedded so a run never depends on the checkout's
/// contents, and the revision is a hash of exactly what was sent.
/// How much of a closing message is kept. Enough for a plan; small enough that a
/// runaway transcript cannot become the task's record.
const SUMMARY_CHARS: usize = 8_000;

#[cfg(test)]
mod tests;
