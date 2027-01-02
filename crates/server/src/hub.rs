//! A code hub is the service that holds a repository, its pull requests, their
//! reviews, checks and comments: GitHub today. This module holds the traits a
//! hub is reached through, what the rest of the server reads from one in the
//! hub's own neutral shapes, and the error a hub call fails with, so `pulls/`
//! reads fields and never one hub's JSON.

use crate::engine::Engine;
use anyhow::Result;
use async_trait::async_trait;
use hulahoop_core::runspec::{CheckAnnotation, ReviewCommentInput};
use std::sync::Arc;
use std::time::Duration;

mod asks;
mod error;
mod issues;
mod registry;
mod types;

pub use asks::{CloseAs, IssueChange, NewIssue, NewLineComment, NewReview, TokenUse};
pub use error::HubError;
pub use issues::{HubIssue, HubIssueComment, HubIssues, HubMilestone};
pub use registry::Hubs;
pub use types::{
    CiRun, ConflictCheck, FailedRun, HubAccount, HubCheck, HubChecks, HubCi, HubFile,
    HubLineComment, HubPull, HubRepo, HubRepoInfo, HubReview, HubUser, MergeHow, MergeState,
};

/// One hub, reached with one token. What only some hubs can do is a trait of
/// its own, answered as an `Option`. Closing an issue, and commenting on one,
/// arrive on [`HubIssues`].
#[async_trait]
pub trait Hub: Send + Sync {
    /// Who the token belongs to.
    async fn account(&self) -> Result<HubAccount>;
    /// The repository as this token sees it.
    async fn repo_info(&self, owner: &str, name: &str) -> Result<HubRepoInfo>;
    /// Whether the repository has any commit yet.
    async fn has_commits(&self, owner: &str, name: &str) -> Result<bool>;
    /// Fails when the token cannot read the repository's pull requests.
    async fn can_list_pulls(&self, owner: &str, name: &str) -> Result<()>;
    /// The pull requests that changed last, open or not: one page of them.
    async fn recent_pulls(&self, owner: &str, name: &str) -> Result<Vec<HubPull>>;
    /// Every open pull request.
    async fn open_pulls(&self, owner: &str, name: &str) -> Result<Vec<HubPull>>;
    /// One pull request, with its line counts and whether it conflicts.
    async fn pull(&self, owner: &str, name: &str, number: i64) -> Result<HubPull>;
    /// The files a pull request changes.
    async fn files(&self, owner: &str, name: &str, number: i64) -> Result<Vec<HubFile>>;
    /// A pull request's reviews, oldest first.
    async fn reviews(&self, owner: &str, name: &str, number: i64) -> Result<Vec<HubReview>>;
    /// The comments on a pull request's lines, oldest first, also those whose
    /// line is gone.
    async fn line_comments(
        &self,
        owner: &str,
        name: &str,
        number: i64,
    ) -> Result<Vec<HubLineComment>>;
    /// The review comments nobody has resolved, as an agent is handed them.
    async fn unresolved_comments(
        &self,
        owner: &str,
        name: &str,
        number: i64,
    ) -> Result<Vec<ReviewCommentInput>>;
    /// Everything reported against the commit `head`.
    async fn checks(&self, owner: &str, name: &str, head: &str) -> Result<HubChecks>;
    /// How many commits `base` has that `head` lacks, or `None` when the hub
    /// does not know one of them.
    async fn behind_by(
        &self,
        owner: &str,
        name: &str,
        base: &str,
        head: &str,
    ) -> Result<Option<i64>>;
    /// Submits a review and its line comments together.
    async fn review(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        review: &NewReview<'_>,
    ) -> Result<HubReview>;
    /// Merges a pull request and answers the merge commit. The hub refuses
    /// when its branch is no longer at `head`.
    async fn merge(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        how: MergeHow,
        head: &str,
    ) -> Result<Option<String>>;
    /// Merges the base into a pull request's branch. The hub refuses when the
    /// branch is no longer at `head`.
    async fn update_branch(&self, owner: &str, name: &str, number: i64, head: &str) -> Result<()>;
    /// Whether a branch is still on the hub.
    async fn branch_exists(&self, owner: &str, name: &str, branch: &str) -> Result<bool>;
    /// Deletes a branch; one that is already gone counts as deleted.
    async fn delete_branch(&self, owner: &str, name: &str, branch: &str) -> Result<()>;
    /// The finished CI runs on `head` that failed and can be run again.
    async fn failed_ci_runs(&self, owner: &str, name: &str, head: &str) -> Result<Vec<FailedRun>>;
    /// One CI run: whether it has finished, and on which attempt.
    async fn ci_run(&self, owner: &str, name: &str, id: i64) -> Result<CiRun>;
    /// Asks the hub to run the failed jobs of one CI run again.
    async fn rerun_failed(&self, owner: &str, name: &str, id: i64) -> Result<()>;
    /// Asking people to review, when the hub can.
    fn reviewer_requests(&self) -> Option<&dyn ReviewerRequests> {
        None
    }
    /// What a check reported line by line, when the hub keeps it.
    fn check_details(&self) -> Option<&dyn CheckDetails> {
        None
    }
    /// A repository's issues, their comments and its milestones, when the hub
    /// has them.
    fn issues(&self) -> Option<&dyn HubIssues> {
        None
    }
}

/// A hub that can be told to ask people for a review.
#[async_trait]
pub trait ReviewerRequests: Send + Sync {
    /// Asks these people to review the pull request, again if they already did.
    async fn request_reviewers(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        logins: &[String],
    ) -> Result<()>;
}

/// A hub whose checks leave notes on lines.
#[async_trait]
pub trait CheckDetails: Send + Sync {
    /// The notes of one check, by [`HubCheck::id`].
    async fn check_notes(
        &self,
        owner: &str,
        name: &str,
        check: i64,
    ) -> Result<Vec<CheckAnnotation>>;
}

/// One kind of hub. `name` is what `repos.hub` and `personal_tokens.provider` hold.
#[async_trait]
pub trait HubKind: Send + Sync {
    /// The name rows know this kind by.
    fn name(&self) -> &'static str;
    /// The owner and name in a remote's address, or `None` when the remote is
    /// not on this kind of hub.
    fn split_remote(&self, remote: &str) -> Option<(String, String)>;
    /// The hub as `token` sees it, at the address `engine` talks to.
    fn client(&self, engine: &Engine, token: &str) -> Arc<dyn Hub>;
    /// Hulahoop's own login there, or `None` when no usable one is stored.
    async fn login(&self, engine: &Engine) -> Result<Option<Arc<dyn HubLogin>>>;
}

/// Hulahoop's own identity on a hub (GitHub: the App).
#[async_trait]
pub trait HubLogin: Send + Sync {
    /// Every repository the login can reach.
    async fn repositories(&self) -> Result<Vec<HubRepo>>;
    /// A token for one repository, no wider than its use needs.
    async fn token(&self, owner: &str, name: &str, to: TokenUse) -> Result<String>;
    /// What a runner job is given to act as this login (GitHub: the App's JWT).
    fn job_grant(&self) -> Result<String>;
    /// The account the login's own pull requests are authored by, when known.
    fn bot_login(&self) -> Option<String>;
    /// Whether the login may write the repository's issues and milestones. A
    /// hub that cannot tell answers yes, and a refused write says otherwise.
    async fn may_write_issues(&self, _owner: &str, _name: &str) -> Result<bool> {
        Ok(true)
    }
}

/// An HTTP client with deadlines. A GitHub call that hangs would otherwise hold a
/// sync, a merge or a person's button press for as long as the socket stays open.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod tests;
