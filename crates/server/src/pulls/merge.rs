//! Merging a pull request on GitHub and recording what follows.

use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use hulahoop_core::IssueStatus;
use serde_json::Value;
use uuid::Uuid;

use super::upkeep::AskedNow;
use super::{
    review_state, LinkedRepo, MergeMethod, MergeableState, PullRequest, ReviewState,
    NO_TOKEN_REASON,
};
use crate::engine::Engine;
use crate::services::{IssueService, PullRequestService};

impl Engine {
    /// Merges on GitHub, then records it: the method becomes the repository's
    /// preselected one, and a linked task in review closes exactly as the
    /// task's own Merge button closes it.
    ///
    /// The gate is checked again here on what GitHub says now, and the merge
    /// is pinned to `head_sha` (the head the person reviewed; the cached one
    /// when not given), so commits pushed since are never merged unseen.
    pub async fn merge_pull_request(
        &self,
        repo_id: Uuid,
        number: i64,
        method: MergeMethod,
        head_sha: Option<&str>,
    ) -> Result<PullRequest> {
        let repo = self
            .linked_repo(repo_id)
            .await?
            .ok_or_else(|| anyhow!("no linked GitHub repository has id {repo_id}"))?;
        let Some((github, login)) = self.personal_github().await? else {
            bail!("{NO_TOKEN_REASON}");
        };
        let seen = match head_sha.map(str::trim).filter(|sha| !sha.is_empty()) {
            Some(sha) => Some(sha.to_string()),
            None => PullRequestService::new(&self.db)
                .find(repo_id, number)
                .await?
                .map(|row| row.head_sha)
                .filter(|sha| !sha.is_empty()),
        };
        let fresh = self
            .fresh_pull(&github, &repo, number, Some(&login))
            .await?;
        if let Some(reason) = &fresh.gate.merge_blocked_reason {
            bail!("{reason}");
        }
        if !fresh.merge_methods.contains(&method) {
            bail!(
                "{} does not allow {} merges",
                repo.full_name(),
                method.as_github()
            );
        }
        let sha = seen.unwrap_or_else(|| fresh.pull_request.head_sha.clone());
        if sha != fresh.pull_request.head_sha {
            bail!(
                "New commits were pushed to #{number} since you looked; review them before merging"
            );
        }
        let merged = github
            .merge(&repo.owner, &repo.name, number, method.as_github(), &sha)
            .await?;

        // GitHub merged it. From here on nothing may report a failure, or the
        // person would press Merge again on a merged pull request: what goes
        // wrong is logged, and the next sync catches the cache up.
        let at = Utc::now().to_rfc3339();
        let pull = merged_pull(&fresh.pull, merged["sha"].as_str(), &at);
        if let Err(error) = self
            .after_merge(&repo, number, method, &pull, merged["sha"].as_str(), &at)
            .await
        {
            tracing::warn!(repo = %repo.full_name(), number, "merged on GitHub, but recording it failed: {error:#}");
        }
        match self.load_pull(repo_id, number).await {
            Ok(Some(pull)) if pull.merged => Ok(pull),
            outcome => {
                if let Err(error) = &outcome {
                    tracing::warn!(
                        number,
                        "merged on GitHub, but reading it back failed: {error:#}"
                    );
                }
                let mut pull = fresh.pull_request;
                pull.merged = true;
                pull.state = "closed".to_string();
                pull.review_state = ReviewState::Merged;
                pull.mergeable = MergeableState::Unknown;
                pull.behind_by = None;
                pull.can_rerun_checks = false;
                pull.can_update_branch = false;
                pull.merged_at = Some(Utc::now());
                Ok(pull)
            }
        }
    }

    /// What follows a merge GitHub accepted: the preselected method, the
    /// cached row and the linked task, all from what was read before the merge
    /// and GitHub's answer to it (`sha`, at `at`).
    async fn after_merge(
        &self,
        repo: &LinkedRepo,
        number: i64,
        method: MergeMethod,
        pull: &Value,
        sha: Option<&str>,
        at: &str,
    ) -> Result<()> {
        PullRequestService::new(&self.db)
            .set_last_merge_method(repo.id, method.as_github())
            .await?;

        let before = PullRequestService::new(&self.db)
            .find(repo.id, number)
            .await?;
        self.store_pull(
            repo,
            pull,
            review_state(pull, &[]),
            AskedNow::default(),
            before.as_ref(),
        )
        .await?;

        // The merge moved a base branch, which can put any other open pull
        // request in conflict without GitHub changing its `updated_at`. Their
        // answers are dropped and read as "checking" until GitHub answers
        // again; the sync asks at once, the conflict check loop after that.
        PullRequestService::new(&self.db)
            .open_conflict_checks(repo.id, number, Utc::now())
            .await?;
        self.request_pull_sync(Some(repo.id));
        self.pull_sync.checks.notify_one();

        let Some(issue) = IssueService::new(&self.db)
            .find_by_pull_request(repo.id, number)
            .await?
        else {
            return Ok(());
        };
        if issue.status_enum() != IssueStatus::InReview {
            return Ok(());
        }
        let Some(sha) = sha else {
            tracing::warn!(repo = %repo.full_name(), number, "GitHub's merge answer named no commit; the task stays in review until the sync");
            return Ok(());
        };
        self.record_github_merge(issue.id, repo.id, sha, Some(at.to_string()))
            .await?;
        Ok(())
    }
}

/// `pull` as the merge GitHub just accepted leaves it. `updated_at` stays as
/// read, so the sync that follows still sees GitHub's newer row and writes
/// GitHub's own merge time over this one.
fn merged_pull(pull: &Value, sha: Option<&str>, at: &str) -> Value {
    let mut merged = pull.clone();
    merged["state"] = Value::from("closed");
    merged["merged"] = Value::from(true);
    merged["merged_at"] = Value::from(at);
    merged["closed_at"] = Value::from(at);
    if let Some(sha) = sha {
        merged["merge_commit_sha"] = Value::from(sha);
    }
    merged
}
