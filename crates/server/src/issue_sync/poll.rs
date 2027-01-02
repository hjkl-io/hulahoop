//! The poll that brings a repository's hub issues in as tasks, closes the
//! issues of finished tasks, and on Two-way publishes tasks as issues.
//!
//! A round reads each syncing repository with Hulahoop's own login: the issues
//! first (`import.rs`), then the comments on them (`comments.rs`). Once
//! both are read it closes the issues of finished tasks (`close.rs`), and on
//! Two-way then writes what the hub lacks (`publish.rs`).

use super::publish::Failures;
use super::IssueSync;
use crate::db::now_rfc3339;
use crate::engine::Engine;
use crate::hub::{Hub, HubError, HubIssues, HubLogin, TokenUse};
use crate::model::Repo;
use crate::services::hub_issue_syncs::HubIssueSync;
use crate::services::{HubIssueSyncService, RepoService};
use anyhow::{anyhow, bail, Error, Result};
use chrono::{DateTime, FixedOffset};
use std::fmt;
use std::fmt::{Display, Formatter};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Notify};
use tokio::time;
use uuid::Uuid;

/// How often every syncing repository is read.
const ISSUE_SYNC_INTERVAL: Duration = Duration::from_secs(120);

/// How the sentence for a missing Issues write permission begins. The problem
/// is stored as its sentence, so this is also how its kind is recognised.
pub(super) const WRITE_DENIED: &str = "Hulahoop's GitHub App may not write issues in";

/// What wakes the issue poll before its interval is up, and what keeps its
/// rounds apart.
#[derive(Default)]
pub struct IssueSyncSignal {
    pub(crate) wake: Notify,
    /// One round at a time: two would file the same issue twice.
    pub(super) running: Mutex<()>,
}

/// One repository's turn in a round.
pub(super) struct Round<'a> {
    pub(super) repo: &'a Repo,
    pub(super) workspace: Uuid,
    pub(super) owner: &'a str,
    pub(super) name: &'a str,
    pub(super) hub: &'a dyn HubIssues,
    /// The repository's sync as it was when the round began.
    pub(super) sync: &'a HubIssueSync,
    /// Hulahoop's own login on the hub.
    pub(super) login: &'a dyn HubLogin,
    /// The account that login writes issues as, when known.
    pub(super) bot_login: Option<String>,
}

/// What a round needs of a repository and its hub, before anything is read.
pub(super) struct Reached {
    sync: HubIssueSync,
    workspace: Uuid,
    owner: String,
    name: String,
    client: Arc<dyn Hub>,
    login: Arc<dyn HubLogin>,
}

impl Reached {
    pub(super) fn round<'a>(&'a self, repo: &'a Repo) -> Result<Round<'a>> {
        let Some(hub) = self.client.issues() else {
            bail!(
                "The hub that holds `{}` has no issues to read.",
                shown_name(repo)
            );
        };
        Ok(Round {
            repo,
            workspace: self.workspace,
            owner: &self.owner,
            name: &self.name,
            hub,
            sync: &self.sync,
            login: self.login.as_ref(),
            bot_login: self.login.bot_login(),
        })
    }
}

/// What stopped a repository's round, by the pass it came from: a hub refuses
/// a read and a write with the same status.
pub(super) enum Stopped {
    /// Reaching the hub or reading from it failed.
    Read(Error),
    /// Closing or publishing failed.
    Write(Error),
    /// The login may not write issues, so nothing was sent.
    WriteDenied,
}

impl Stopped {
    fn error(&self) -> Option<&Error> {
        match self {
            Self::Read(error) | Self::Write(error) => Some(error),
            Self::WriteDenied => None,
        }
    }
}

impl Display for Stopped {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) | Self::Write(error) => write!(f, "{error:#}"),
            Self::WriteDenied => f.write_str("the login may not write issues"),
        }
    }
}

impl Engine {
    /// The issue poll: once at start, then every [`ISSUE_SYNC_INTERVAL`], or
    /// sooner when a repository is set to Inbound or Two-way or a task with an
    /// issue finishes. A failed round is logged and tried again.
    pub async fn issue_sync_loop(self: Arc<Self>) {
        loop {
            if let Err(error) = self.sync_issues(None).await {
                tracing::warn!("issue sync failed: {error:#}");
            }
            tokio::select! {
                _ = time::sleep(ISSUE_SYNC_INTERVAL) => {}
                _ = self.issue_sync.wake.notified() => {}
            }
        }
    }

    /// One round over every repository whose issues are synced, or over
    /// `only`. What stops one repository is recorded on it and the next is
    /// tried; a rate limit ends the round. Fails only when the database does.
    pub async fn sync_issues(&self, only: Option<Uuid>) -> Result<()> {
        let _running = self.issue_sync.running.lock().await;
        if self.github_cache.rate_limited().is_some() {
            return Ok(());
        }
        let syncs = HubIssueSyncService::new(&self.db);
        for repo in RepoService::new(&self.db).syncing().await? {
            if only.is_some_and(|only| only != repo.id) {
                continue;
            }
            let problem = match self.sync_repo_issues(&repo).await {
                Ok(()) => None,
                Err(stopped) => {
                    tracing::warn!("issues of {} were not synced: {stopped}", repo.name);
                    if let Some(until) = stopped.error().and_then(HubError::rate_limit) {
                        self.github_cache.limit_until(until);
                        return Ok(());
                    }
                    Some(worded(&repo, &stopped))
                }
            };
            syncs.set_problem(repo.id, problem.as_deref()).await?;
        }
        Ok(())
    }

    /// Reads what changed in one repository, then closes the issues of its
    /// finished tasks and, on Two-way, publishes what its hub lacks.
    async fn sync_repo_issues(&self, repo: &Repo) -> Result<(), Stopped> {
        let reached = self.reach(repo).await.map_err(Stopped::Read)?;
        let round = reached.round(repo).map_err(Stopped::Read)?;
        self.read_round(&round).await.map_err(Stopped::Read)?;
        let mode = RepoService::new(&self.db).issue_sync(repo.id).await;
        let mode = mode.map_err(Stopped::Read)?;
        if mode == IssueSync::Off {
            return Ok(());
        }
        // Asked with nothing to send too, so that a missing permission shows
        // before anybody finishes a task.
        let allowed = round.login.may_write_issues(round.owner, round.name);
        if !allowed.await.map_err(Stopped::Write)? {
            return Err(Stopped::WriteDenied);
        }
        self.write_round(&round, mode).await.map_err(Stopped::Write)
    }

    /// The write passes. One refused issue stops neither.
    async fn write_round(&self, round: &Round<'_>, mode: IssueSync) -> Result<()> {
        let mut failures = Failures::default();
        self.close_issues(round, &mut failures).await?;
        if mode == IssueSync::TwoWay {
            self.publish_issues(round, &mut failures).await?;
        }
        failures.outcome()
    }

    /// Finds the repository on its hub, with Hulahoop's own login.
    pub(super) async fn reach(&self, repo: &Repo) -> Result<Reached> {
        // First, so that there is a row to record a problem on.
        let sync = self.begun_sync(repo.id).await?;
        let unreachable = || {
            anyhow!(
                "GitHub is not connected, or its App cannot reach `{}`.",
                shown_name(repo)
            )
        };
        let token = self.repo_token(repo, TokenUse::Repository).await;
        let token = token.ok_or_else(unreachable)?;
        let kind = self.hubs.get(&repo.hub)?;
        let login = kind.login(self).await.ok().flatten();
        let login = login.ok_or_else(unreachable)?;
        let remote = repo.remote_url.as_deref().unwrap_or_default();
        let (owner, name) = kind
            .split_remote(remote)
            .ok_or_else(|| anyhow!("`{}` has no remote on a code hub.", repo.name))?;
        let workspace = RepoService::new(&self.db)
            .workspace_of(repo.id)
            .await?
            .ok_or_else(|| anyhow!("repository {} not found", repo.id))?;
        Ok(Reached {
            sync,
            workspace,
            owner,
            name,
            client: kind.client(self, &token),
            login,
        })
    }

    /// The two read passes. Each cursor is stored as far as its pass came, also
    /// when the pass then failed.
    async fn read_round(&self, round: &Round<'_>) -> Result<()> {
        let repo_id = round.repo.id;
        let syncs = HubIssueSyncService::new(&self.db);
        let (issues, outcome) = self.import_issues(round).await;
        syncs
            .advance(repo_id, issues.as_deref(), None, &now_rfc3339())
            .await?;
        outcome?;

        let upto = issues
            .as_deref()
            .or(round.sync.issues_seen_until.as_deref());
        let (comments, outcome) = self.import_comments(round, upto).await;
        syncs
            .advance(repo_id, None, comments.as_deref(), &now_rfc3339())
            .await?;
        outcome
    }

    /// The repository's sync, which begins now when it never did: a repository
    /// can have been on Inbound since before there was a poll.
    async fn begun_sync(&self, repo_id: Uuid) -> Result<HubIssueSync> {
        let syncs = HubIssueSyncService::new(&self.db);
        if let Some(sync) = syncs.get(repo_id).await? {
            return Ok(sync);
        }
        syncs.begin(repo_id, &now_rfc3339()).await?;
        syncs
            .get(repo_id)
            .await?
            .ok_or_else(|| anyhow!("the issue sync of repository {repo_id} did not begin"))
    }
}

/// A moment in RFC 3339, ours or a hub's. The two write it differently, so
/// moments are compared parsed and never as text.
pub(super) fn parsed(text: Option<&str>) -> Option<DateTime<FixedOffset>> {
    DateTime::parse_from_rfc3339(text?).ok()
}

/// The repository as a problem names it.
pub(super) fn shown_name(repo: &Repo) -> String {
    repo.full_name().unwrap_or_else(|| repo.name.clone())
}

/// What a person reads when Hulahoop's login may not write issues.
pub(super) fn write_denied(repo: &Repo) -> String {
    format!(
        "{WRITE_DENIED} `{}`: closing an issue and posting a comment will not work, and on Two-way nothing is published. Grant it Issues: Read and write.",
        shown_name(repo)
    )
}

/// What a person reads when a repository's issues could not be synced.
fn worded(repo: &Repo, stopped: &Stopped) -> String {
    let status = |error| HubError::of(error).and_then(|refused| refused.status);
    match stopped {
        Stopped::Read(error) if status(error) == Some(403) => format!(
            "Hulahoop's GitHub App may not read issues in `{}`. Grant it the Issues permission.",
            shown_name(repo)
        ),
        Stopped::Write(error) if !matches!(status(error), Some(401 | 403)) => format!("{error:#}"),
        Stopped::WriteDenied | Stopped::Write(_) => write_denied(repo),
        Stopped::Read(error) => format!("{error:#}"),
    }
}
