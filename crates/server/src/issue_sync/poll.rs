//! The poll that brings a repository's hub issues in as tasks.
//!
//! A round reads each syncing repository with Hulahoop's own login: the issues
//! first (`import.rs`), then the comments on them (`comments.rs`).

use crate::db::now_rfc3339;
use crate::engine::Engine;
use crate::hub::{HubError, HubIssues, TokenUse};
use crate::model::Repo;
use crate::services::hub_issue_syncs::HubIssueSync;
use crate::services::{HubIssueSyncService, RepoService};
use anyhow::{anyhow, bail, Error, Result};
use chrono::{DateTime, FixedOffset};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Notify};
use tokio::time;
use uuid::Uuid;

/// How often every syncing repository is read.
const ISSUE_SYNC_INTERVAL: Duration = Duration::from_secs(120);

/// What wakes the issue poll before its interval is up, and what keeps its
/// rounds apart.
#[derive(Default)]
pub struct IssueSyncSignal {
    pub(super) wake: Notify,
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
}

impl Engine {
    /// The issue poll: once at start, then every [`ISSUE_SYNC_INTERVAL`], or
    /// sooner when a repository is set to Inbound. A failed round is logged
    /// and tried again.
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
                Err(error) => {
                    tracing::warn!("issues of {} were not synced: {error:#}", repo.name);
                    if let Some(until) = HubError::rate_limit(&error) {
                        self.github_cache.limit_until(until);
                        return Ok(());
                    }
                    Some(worded(&repo, &error))
                }
            };
            syncs.set_problem(repo.id, problem.as_deref()).await?;
        }
        Ok(())
    }

    /// Reads what changed in one repository. Each cursor is stored as far as
    /// its pass came, also when the pass then failed.
    async fn sync_repo_issues(&self, repo: &Repo) -> Result<()> {
        // First, so that there is a row to record a problem on.
        let sync = self.begun_sync(repo.id).await?;
        let Some(token) = self.repo_token(repo, TokenUse::Repository).await else {
            bail!(
                "GitHub is not connected, or its App cannot reach `{}`.",
                shown_name(repo)
            );
        };
        let kind = self.hubs.get(&repo.hub)?;
        let remote = repo.remote_url.as_deref().unwrap_or_default();
        let (owner, name) = kind
            .split_remote(remote)
            .ok_or_else(|| anyhow!("`{}` has no remote on a code hub.", repo.name))?;
        let client = kind.client(self, &token);
        let Some(hub) = client.issues() else {
            bail!(
                "The hub that holds `{}` has no issues to read.",
                shown_name(repo)
            );
        };
        let workspace = RepoService::new(&self.db)
            .workspace_of(repo.id)
            .await?
            .ok_or_else(|| anyhow!("repository {} not found", repo.id))?;
        let round = Round {
            repo,
            workspace,
            owner: &owner,
            name: &name,
            hub,
            sync: &sync,
        };

        let syncs = HubIssueSyncService::new(&self.db);
        let (issues, outcome) = self.import_issues(&round).await;
        syncs
            .advance(repo.id, issues.as_deref(), None, &now_rfc3339())
            .await?;
        outcome?;

        let upto = issues.as_deref().or(sync.issues_seen_until.as_deref());
        let (comments, outcome) = self.import_comments(&round, upto).await;
        syncs
            .advance(repo.id, None, comments.as_deref(), &now_rfc3339())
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
fn shown_name(repo: &Repo) -> String {
    repo.full_name().unwrap_or_else(|| repo.name.clone())
}

/// What a person reads when a repository's issues could not be synced.
fn worded(repo: &Repo, error: &Error) -> String {
    match HubError::of(error).and_then(|refused| refused.status) {
        Some(403) => format!(
            "Hulahoop's GitHub App may not read issues in `{}`. Grant it the Issues permission.",
            shown_name(repo)
        ),
        _ => format!("{error:#}"),
    }
}
