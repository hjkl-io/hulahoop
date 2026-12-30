//! The background sync: bringing the cached pull requests in step with GitHub.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{bail, Context as _, Result};
use chrono::{DateTime, Utc};
use tokio::time;
use tokio::time::Instant;
use uuid::Uuid;

use super::cache::rate_limit_reason;
use super::reading::{parse_time, timestamp};
use super::upkeep::AskedNow;
use super::{
    ci_state, review, review_state, CiState, LinkedRepo, MergeableState, Review, ReviewState,
    CI_RECHECK_MINUTES, KEEP_CLOSED_DAYS, SYNCED_AT_KEY, SYNC_INTERVAL,
};
use crate::db;
use crate::engine::Engine;
use crate::github::Github;
use crate::hub::{ConflictCheck, HubError, HubPull};
use crate::services::pull_requests::{CachedPull, PullRecord};
use crate::services::{PullRequestService, SettingService};

impl Engine {
    /// Asks the background sync to run now. `Some(repo)` narrows it to that
    /// repository; `None` syncs all of them.
    pub fn request_pull_sync(&self, repo_id: Option<Uuid>) {
        {
            let mut pending = match self.pull_sync.pending.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            match repo_id {
                Some(id) => pending.repos.push(id),
                None => pending.all = true,
            }
        }
        self.pull_sync.wake.notify_one();
    }

    /// The background sync: once at start, then every [`SYNC_INTERVAL`] or
    /// sooner when something asks. A failed sync is logged and tried again on
    /// the next round; per-repository problems are recorded, not raised.
    pub async fn pull_sync_loop(self: Arc<Self>) {
        let mut only: Option<Vec<Uuid>> = None;
        // A fixed deadline: an early, narrowed sync must not push the next full
        // one back, or a busy server would never sync every repository.
        let mut due = Instant::now();
        loop {
            if only.is_none() {
                due = Instant::now() + SYNC_INTERVAL;
            }
            if let Err(error) = self.sync_pull_requests(only.as_deref()).await {
                tracing::warn!("pull request sync failed: {error:#}");
            }
            only = tokio::select! {
                _ = time::sleep_until(due) => None,
                _ = self.pull_sync.wake.notified() => self.pull_sync.take(),
            };
        }
    }

    /// Brings the cache in step with GitHub for every linked repository, or the
    /// ones named. One repository GitHub refuses does not stop the others: its
    /// reason is recorded and shown, and the rest sync.
    pub async fn sync_pull_requests(&self, only: Option<&[Uuid]>) -> Result<DateTime<Utc>> {
        let synced = self.sync_linked_repos(only).await;
        // A sync may have opened conflict checks, or answered them.
        self.pull_sync.checks.notify_one();
        synced
    }

    async fn sync_linked_repos(&self, only: Option<&[Uuid]>) -> Result<DateTime<Utc>> {
        let _running = self.pull_sync.running.lock().await;
        if let Some(until) = self.github_cache.rate_limited() {
            bail!("{}", rate_limit_reason(until));
        }
        for repo in self.linked_repos().await? {
            if only.is_some_and(|only| !only.contains(&repo.id)) {
                continue;
            }
            let problem = match self.sync_repo(&repo).await {
                Ok(()) => None,
                Err(error) => {
                    tracing::warn!(repo = %repo.full_name(), "pull request sync: {error:#}");
                    if let Some(until) = HubError::rate_limit(&error) {
                        // Every further call would be refused too: stop here,
                        // say until when, and leave the other repositories as
                        // they were.
                        self.github_cache.limit_until(until);
                        let reason = rate_limit_reason(until);
                        PullRequestService::new(&self.db)
                            .set_sync_problem(repo.id, &reason)
                            .await?;
                        bail!("{reason}");
                    }
                    Some(format!("{error:#}"))
                }
            };
            PullRequestService::new(&self.db)
                .record_sync(repo.id, problem)
                .await?;
        }
        let now = Utc::now();
        SettingService::new(&self.db)
            .set(SYNCED_AT_KEY, &now.to_rfc3339())
            .await?;
        Ok(now)
    }

    /// One repository: the hundred most recently updated pull requests and
    /// every open one. Reviews are read again when a pull request changed, CI
    /// when its head moved, while it runs, and every few minutes otherwise.
    async fn sync_repo(&self, repo: &LinkedRepo) -> Result<()> {
        let full = repo.full_name();
        let listing = format!("could not list pull requests in {full}");
        // The first listing picks the client: the person's token, or the App
        // when the token cannot see this repository.
        let (github, recent) = self
            .read_github(repo, |github| {
                let (owner, name) = (repo.owner.clone(), repo.name.clone());
                async move {
                    let recent = github.pulls_page(&owner, &name, "all", 1).await?;
                    Ok((github, recent))
                }
            })
            .await
            .context(listing.clone())?;
        let mut seen: HashMap<i64, HubPull> = HashMap::new();
        let open = github
            .open_pulls(&repo.owner, &repo.name)
            .await
            .context(listing)?;
        for pull in recent.into_iter().chain(open) {
            seen.insert(pull.number, pull);
        }

        // When a pull request last merged in this repository. A merge moves a
        // base branch, which can put any other open pull request in conflict
        // without GitHub touching that one's `updated_at`; its conflict check
        // is asked again when it is older than this.
        let last_merge = seen
            .values()
            .filter_map(|pull| parse_time(pull.merged_at.as_deref()))
            .max();
        self.open_checks_after_seen_merge(repo, last_merge).await?;

        let cached: HashMap<i64, CachedPull> = PullRequestService::new(&self.db)
            .of_repo(repo.id)
            .await?
            .into_iter()
            .map(|row| (row.number, row))
            .collect();

        let cutoff = Utc::now() - chrono::Duration::days(KEEP_CLOSED_DAYS);
        for (number, listed) in &seen {
            let open = listed.state == "open";
            let closed_at = parse_time(listed.closed_at.as_deref())
                .or(parse_time(listed.updated_at.as_deref()));
            if !open && closed_at.is_some_and(|at| at < cutoff) {
                continue;
            }
            let before = cached.get(number);
            if let Err(error) = self
                .refresh_pull(&github, repo, listed, before, last_merge)
                .await
            {
                if HubError::rate_limit(&error).is_some() {
                    return Err(error);
                }
                tracing::warn!(repo = %full, number, "pull request sync: {error:#}");
            }
        }

        // An open pull request that fell out of both listings closed some time
        // ago; ask for it directly so the cache does not keep it open forever.
        for (number, row) in &cached {
            if row.state != "open" || seen.contains_key(number) {
                continue;
            }
            match github.pull(&repo.owner, &repo.name, *number).await {
                Ok(pull) => {
                    if let Err(error) = self
                        .refresh_pull(&github, repo, &pull, Some(row), last_merge)
                        .await
                    {
                        tracing::warn!(repo = %full, number, "pull request sync: {error:#}");
                    }
                }
                // Only GitHub saying it is gone removes it; an outage, a
                // timeout or a rate limit keeps the row for the next round.
                Err(error) if HubError::is_gone(&error) => {
                    PullRequestService::new(&self.db)
                        .delete(repo.id, *number)
                        .await?;
                }
                Err(error) => {
                    if HubError::rate_limit(&error).is_some() {
                        return Err(error);
                    }
                    tracing::warn!(repo = %full, number, "pull request sync: {error:#}");
                }
            }
        }

        PullRequestService::new(&self.db)
            .prune_closed(repo.id, &cutoff.to_rfc3339())
            .await?;
        Ok(())
    }

    /// Updates one cached pull request from its listing, asking GitHub for
    /// more only where the listing says something changed. `last_merge` is when
    /// a pull request last merged in the repository, which may have moved this
    /// one's base branch.
    async fn refresh_pull(
        &self,
        github: &Github,
        repo: &LinkedRepo,
        listed: &HubPull,
        before: Option<&CachedPull>,
        last_merge: Option<DateTime<Utc>>,
    ) -> Result<()> {
        let number = listed.number;
        let open = listed.state == "open";
        let updated = parse_time(listed.updated_at.as_deref());
        let changed = before.is_none_or(|row| Some(row.updated_at) != updated);
        let recheck =
            |at: DateTime<Utc>| Utc::now() - at > chrono::Duration::minutes(CI_RECHECK_MINUTES);

        // The listing carries no conflict check, so an open pull request is
        // read on its own when that check is due: when the listing changed,
        // when the answer is unknown (GitHub computes it in the background and
        // says null until it is done), when it is old, or when another pull
        // request merged since. GitHub's merge times are whole seconds, so a
        // merge in the same second as the check counts as after it.
        let conflicts_due = open
            && !listed.merged
            && (changed
                || before.is_none_or(|row| {
                    row.mergeable.is_none()
                        || row.conflict_check_since.is_some()
                        || row.mergeable_checked_at.is_none_or(|at| {
                            recheck(at)
                                || last_merge.is_some_and(|merged| {
                                    merged + chrono::Duration::seconds(1) > at
                                })
                        })
                }));

        // The listing has no line counts nor the conflict check; the pull
        // request itself has both. One read serves both, and a payload that
        // is already the pull request itself is not read again.
        let whole = listed.conflicts != ConflictCheck::NotAsked;
        let pull = if !whole && ((changed && listed.additions.is_none()) || conflicts_due) {
            github.pull(&repo.owner, &repo.name, number).await?
        } else {
            listed.clone()
        };
        let mergeable = MergeableState::from_hub(pull.conflicts);
        let behind_by = if conflicts_due {
            self.read_behind_by(github, repo, &pull).await?
        } else {
            None
        };

        let head = pull.head_sha.as_str();
        // Reviews do not always move `updated_at`, so they are read again on
        // the same clock as CI, not only when the listing says it changed.
        let stale = before.is_none_or(|row| row.ci_checked_at.is_none_or(recheck));
        let review: Review = if !open || pull.merged || pull.draft {
            review_state(&pull, &[]).into()
        } else if changed || stale {
            let reviews = github.reviews(&repo.owner, &repo.name, number).await?;
            review(&pull, &reviews)
        } else {
            before
                .map(|row| ReviewState::parse(&row.review_state))
                .unwrap_or(ReviewState::ReviewRequested)
                .into()
        };

        let ci_due = stale
            || before.is_some_and(|row| {
                row.head_sha != head || row.ci_state == CiState::Running.as_str()
            });
        let ci = if open && ci_due && !head.is_empty() {
            let wait = self.rerun_wait(github, repo, number, head).await?;
            let runs = github.check_runs(&repo.owner, &repo.name, head).await?;
            let combined = github
                .combined_status(&repo.owner, &repo.name, head)
                .await?;
            Some(
                self.settle_rerun_wait(wait, ci_state(&runs, &combined))
                    .await?,
            )
        } else {
            None
        };
        let asked = AskedNow {
            ci,
            mergeable,
            behind_by,
        };
        self.store_pull(repo, &pull, review, asked, before).await
    }

    /// Writes one pull request into the cache. What `asked` leaves `None` was
    /// not asked this time, which keeps what was cached; a count behind the
    /// base is kept only for the same head. Only an open pull request keeps a
    /// conflict check or that count: a closed or merged one has no base to
    /// conflict with or fall behind any more.
    pub(super) async fn store_pull(
        &self,
        repo: &LinkedRepo,
        pull: &HubPull,
        review: impl Into<Review>,
        asked: AskedNow,
        before: Option<&CachedPull>,
    ) -> Result<()> {
        let (ci, mergeable) = (asked.ci, asked.mergeable);
        let count = |count: Option<i64>, cached: Option<i64>| count.or(cached).unwrap_or(0);
        let review: Review = review.into();
        let changes_requested = review
            .changes_requested
            .or(before.map(|row| row.changes_requested))
            .unwrap_or(0);
        let now = db::now_rfc3339();
        let ci_state = ci
            .or_else(|| before.map(|row| CiState::parse(&row.ci_state)))
            .unwrap_or(CiState::None);
        let ci_checked_at = if ci.is_some() {
            Some(now.clone())
        } else {
            before.and_then(|row| row.ci_checked_at.map(|at| at.to_rfc3339()))
        };
        let conflicts_answered = matches!(
            mergeable,
            Some(MergeableState::Clean | MergeableState::Conflicting)
        );
        let open = pull.state == "open" && !pull.merged;
        let head = pull.head_sha.as_str();
        let behind_by = asked.behind_by_to_store(open, head, before);
        let (mergeable, mergeable_checked_at) = if !open {
            (None, None)
        } else if let Some(state) = mergeable {
            (state.as_db().map(str::to_string), Some(now.clone()))
        } else {
            (
                before.and_then(|row| row.mergeable.clone()),
                before.and_then(|row| row.mergeable_checked_at.map(|at| at.to_rfc3339())),
            )
        };
        let repo_name = repo.full_name();
        let requested = serde_json::to_string(&pull.requested_reviewers)?;
        PullRequestService::new(&self.db)
            .store(PullRecord {
                repo_id: repo.id,
                number: pull.number,
                repo_name: &repo_name,
                title: &pull.title,
                url: &pull.url,
                state: if pull.state.is_empty() {
                    "open"
                } else {
                    &pull.state
                },
                draft: pull.draft,
                merged: pull.merged,
                author_login: &pull.author.login,
                author_avatar_url: pull.author.avatar_url.clone(),
                head_ref: &pull.head_ref,
                head_sha: head,
                base_ref: &pull.base_ref,
                additions: count(pull.additions, before.map(|row| row.additions)),
                deletions: count(pull.deletions, before.map(|row| row.deletions)),
                changed_files: count(pull.changed_files, before.map(|row| row.changed_files)),
                review_state: review.state.as_str(),
                changes_requested,
                requested_reviewers: &requested,
                ci_state: ci_state.as_str(),
                ci_checked_at,
                mergeable,
                mergeable_checked_at,
                conflicts_answered,
                behind_by,
                created_at: timestamp(pull.created_at.as_deref()).unwrap_or_else(|| now.clone()),
                updated_at: timestamp(pull.updated_at.as_deref()).unwrap_or_else(|| now.clone()),
                merged_at: timestamp(pull.merged_at.as_deref()),
                closed_at: timestamp(pull.closed_at.as_deref()),
            })
            .await
    }
}
