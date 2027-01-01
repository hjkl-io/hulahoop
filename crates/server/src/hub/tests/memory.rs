//! A hub kept in memory: pull requests that open, move, are reviewed, checked
//! and merged. It has issues, cannot ask for reviewers and keeps no check
//! notes, and records when it is asked whether it can.

use super::memory_issues::Issues;
use crate::engine::Engine;
use crate::hub::{
    CheckDetails, CiRun, ConflictCheck, FailedRun, Hub, HubAccount, HubCheck, HubChecks, HubCi,
    HubError, HubFile, HubIssues, HubKind, HubLineComment, HubLogin, HubPull, HubRepo, HubRepoInfo,
    HubReview, HubUser, MergeHow, NewReview, ReviewerRequests, TokenUse,
};
use anyhow::{Error, Result};
use async_trait::async_trait;
use chrono::Utc;
use hulahoop_core::runspec::ReviewCommentInput;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// The name the kind is known by, in `repos.hub` and beside the token.
pub(crate) const MEMORY: &str = "memory";
/// The person's token, and the login it belongs to.
pub(crate) const TOKEN: &str = "memory-token-1234";
pub(crate) const ME: &str = "rez";
/// Hulahoop's own login: its account, what a job is given to act as it, and
/// the token it hands out for a repository.
pub(crate) const BOT: &str = "memory-bot";
pub(crate) const GRANT: &str = "memory-grant";
pub(crate) const REPO_TOKEN: &str = "memory-repo-token";
/// The commit every merge answers with.
pub(crate) const MERGE: &str = "feedfacecafe0123456789";
/// The calls this hub does not answer.
pub(crate) const REFUSED: [&str; 4] = ["update_branch", "failed_ci_runs", "ci_run", "rerun_failed"];

/// The memory hub as a kind, under the name it is known by: remotes read
/// `memory://owner/name`. Every client it hands out is the same hub, so
/// repositories that must not share issues need a kind each.
pub(crate) struct MemoryKind(pub(crate) Arc<MemoryHub>, pub(crate) &'static str);

#[async_trait]
impl HubKind for MemoryKind {
    fn name(&self) -> &'static str {
        self.1
    }

    fn split_remote(&self, remote: &str) -> Option<(String, String)> {
        let (owner, name) = remote.strip_prefix("memory://")?.split_once('/')?;
        Some((owner.to_string(), name.to_string()))
    }

    fn client(&self, _engine: &Engine, token: &str) -> Arc<dyn Hub> {
        self.0.state().tokens.push(token.to_string());
        self.0.clone()
    }

    async fn login(&self, _engine: &Engine) -> Result<Option<Arc<dyn HubLogin>>> {
        Ok(Some(Arc::new(MemoryLogin(self.0.clone()))))
    }
}

/// Hulahoop's login on the hub: a fixed account, grant and token. Whether it
/// may write issues is the hub's to say.
struct MemoryLogin(Arc<MemoryHub>);

#[async_trait]
impl HubLogin for MemoryLogin {
    async fn repositories(&self) -> Result<Vec<HubRepo>> {
        Ok(Vec::new())
    }

    async fn token(&self, _: &str, _: &str, _: TokenUse) -> Result<String> {
        Ok(REPO_TOKEN.to_string())
    }

    fn job_grant(&self) -> Result<String> {
        Ok(GRANT.to_string())
    }

    fn bot_login(&self) -> Option<String> {
        Some(BOT.to_string())
    }

    async fn may_write_issues(&self, _: &str, _: &str) -> Result<bool> {
        self.0.log("may_write_issues");
        Ok(!self.0.denies_issue_writes())
    }
}

#[derive(Default)]
struct State {
    pulls: HashMap<i64, HubPull>,
    reviews: HashMap<i64, Vec<HubReview>>,
    /// By the commit they were reported on.
    checks: HashMap<String, Vec<HubCheck>>,
    merges: Vec<(i64, MergeHow, String)>,
    calls: Vec<&'static str>,
    probes: Vec<&'static str>,
    tokens: Vec<String>,
}

impl State {
    fn pull(&self, method: &str, number: i64) -> Result<&HubPull> {
        self.pulls
            .get(&number)
            .ok_or_else(|| refusal(method, 404, "Not Found"))
    }

    /// Changes a pull request and moves its `updated_at`: the sync reads its
    /// reviews and checks again only when that moved.
    fn change(&mut self, number: i64, change: impl FnOnce(&mut HubPull)) {
        let pull = self.pulls.get_mut(&number).expect("no such pull request");
        change(pull);
        pull.updated_at = Some(Utc::now().to_rfc3339());
    }

    /// The pull requests as a listing holds them: without line counts, and
    /// without an answer about conflicts.
    fn listed(&self, open_only: bool) -> Vec<HubPull> {
        self.pulls
            .values()
            .filter(|pull| !open_only || pull.state == "open")
            .map(|pull| HubPull {
                additions: None,
                deletions: None,
                changed_files: None,
                conflicts: ConflictCheck::NotAsked,
                ..pull.clone()
            })
            .collect()
    }
}

/// The hub. What the test does to it is not logged; what the server calls is.
#[derive(Default)]
pub(crate) struct MemoryHub(Mutex<State>, pub(super) Mutex<Issues>);

impl MemoryHub {
    /// Opens a pull request of the branch `widen` at `head`.
    pub(crate) fn open(&self, number: i64, head: &str, author: &str) {
        let now = Utc::now().to_rfc3339();
        let pull = HubPull {
            number,
            title: "Widen the widget".into(),
            url: format!("memory://acme/widgets/pull/{number}"),
            body: None,
            state: "open".into(),
            draft: false,
            merged: false,
            merged_at: None,
            closed_at: None,
            created_at: Some(now.clone()),
            updated_at: Some(now),
            merge_commit_sha: None,
            author: HubUser {
                login: author.into(),
                avatar_url: None,
                bot: author == BOT,
            },
            head_ref: "widen".into(),
            head_sha: head.into(),
            head_repo: Some("acme/widgets".into()),
            base_ref: "main".into(),
            additions: Some(3),
            deletions: Some(1),
            changed_files: Some(1),
            conflicts: ConflictCheck::Clean,
            requested_reviewers: Vec::new(),
        };
        self.state().pulls.insert(number, pull);
    }

    /// Moves a pull request's branch to `head`.
    pub(crate) fn push(&self, number: i64, head: &str) {
        self.state()
            .change(number, |pull| pull.head_sha = head.into());
    }

    /// Reports a finished check on the pull request's head, replacing the one
    /// of that name. One that failed says it left notes, so a hub that keeps
    /// them would be asked for them.
    pub(crate) fn set_check(&self, number: i64, name: &str, conclusion: &str) {
        let mut state = self.state();
        state.change(number, |_| {});
        let head = state.pulls[&number].head_sha.clone();
        let checks = state.checks.entry(head).or_default();
        checks.retain(|check| check.name != name);
        checks.push(HubCheck {
            id: Some(7),
            name: name.into(),
            status: "completed".into(),
            conclusion: Some(conclusion.into()),
            url: None,
            title: None,
            summary: None,
            notes: if conclusion == "failure" { 2 } else { 0 },
        });
    }

    /// The name of every method called so far, in order.
    pub(crate) fn calls(&self) -> Vec<&'static str> {
        self.state().calls.clone()
    }

    /// The optional capabilities the server asked for, in order.
    pub(crate) fn probes(&self) -> Vec<&'static str> {
        self.state().probes.clone()
    }

    /// Every token a client was opened with.
    pub(crate) fn tokens(&self) -> Vec<String> {
        self.state().tokens.clone()
    }

    pub(crate) fn reviews_of(&self, number: i64) -> Vec<HubReview> {
        self.state()
            .reviews
            .get(&number)
            .cloned()
            .unwrap_or_default()
    }

    /// Every merge: the pull request, the way and the head it was pinned to.
    pub(crate) fn merges(&self) -> Vec<(i64, MergeHow, String)> {
        self.state().merges.clone()
    }

    /// The highest number a pull request has, 0 when there is none.
    pub(super) fn last_pull(&self) -> i64 {
        self.state().pulls.keys().copied().max().unwrap_or_default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    pub(super) fn log(&self, method: &'static str) {
        self.state().calls.push(method);
    }

    /// Logs a call and hands out the state it is answered from.
    fn called(&self, method: &'static str) -> MutexGuard<'_, State> {
        self.log(method);
        self.state()
    }

    fn refuse<T>(&self, method: &'static str) -> Result<T> {
        self.log(method);
        Err(refusal(method, 501, "Not Implemented"))
    }
}

/// A refusal worded as every hub's is.
pub(super) fn refusal(method: &str, status: u16, reason: &str) -> Error {
    Error::new(HubError {
        status: Some(status),
        message: format!("Memory refused {method} ({status}): {reason}"),
        rate_limited_until: None,
    })
}

fn sum_of(checks: &[HubCheck]) -> HubCi {
    let done = |check: &HubCheck| check.status == "completed";
    let passed = |check: &HubCheck| check.conclusion.as_deref() == Some("success");
    if checks.is_empty() {
        HubCi::None
    } else if checks.iter().any(|check| done(check) && !passed(check)) {
        HubCi::Failing
    } else if !checks.iter().all(done) {
        HubCi::Running
    } else {
        HubCi::Passing
    }
}

#[async_trait]
impl Hub for MemoryHub {
    async fn account(&self) -> Result<HubAccount> {
        self.log("account");
        Ok(HubAccount {
            login: ME.into(),
            name: None,
            avatar_url: None,
        })
    }

    async fn repo_info(&self, _: &str, _: &str) -> Result<HubRepoInfo> {
        self.log("repo_info");
        Ok(HubRepoInfo {
            description: None,
            can_push: Some(true),
            merge_methods: vec![MergeHow::Squash, MergeHow::Merge, MergeHow::Rebase],
        })
    }

    async fn has_commits(&self, _: &str, _: &str) -> Result<bool> {
        self.log("has_commits");
        Ok(true)
    }

    async fn can_list_pulls(&self, _: &str, _: &str) -> Result<()> {
        self.log("can_list_pulls");
        Ok(())
    }

    async fn recent_pulls(&self, _: &str, _: &str) -> Result<Vec<HubPull>> {
        Ok(self.called("recent_pulls").listed(false))
    }

    async fn open_pulls(&self, _: &str, _: &str) -> Result<Vec<HubPull>> {
        Ok(self.called("open_pulls").listed(true))
    }

    async fn pull(&self, _: &str, _: &str, number: i64) -> Result<HubPull> {
        self.called("pull").pull("pull", number).cloned()
    }

    async fn files(&self, _: &str, _: &str, _: i64) -> Result<Vec<HubFile>> {
        self.log("files");
        Ok(Vec::new())
    }

    async fn reviews(&self, _: &str, _: &str, number: i64) -> Result<Vec<HubReview>> {
        let state = self.called("reviews");
        Ok(state.reviews.get(&number).cloned().unwrap_or_default())
    }

    async fn line_comments(&self, _: &str, _: &str, _: i64) -> Result<Vec<HubLineComment>> {
        self.log("line_comments");
        Ok(Vec::new())
    }

    async fn unresolved_comments(
        &self,
        _: &str,
        _: &str,
        _: i64,
    ) -> Result<Vec<ReviewCommentInput>> {
        self.log("unresolved_comments");
        Ok(Vec::new())
    }

    async fn checks(&self, _: &str, _: &str, head: &str) -> Result<HubChecks> {
        let state = self.called("checks");
        let checks = state.checks.get(head).cloned().unwrap_or_default();
        Ok(HubChecks {
            state: sum_of(&checks),
            checks,
        })
    }

    async fn behind_by(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Option<i64>> {
        self.log("behind_by");
        Ok(Some(0))
    }

    async fn review(
        &self,
        _: &str,
        _: &str,
        number: i64,
        review: &NewReview<'_>,
    ) -> Result<HubReview> {
        let mut state = self.called("review");
        let head = state.pull("review", number)?.head_sha.clone();
        let verdict = if review.approve {
            "APPROVED"
        } else {
            "CHANGES_REQUESTED"
        };
        let sent = HubReview {
            author: ME.into(),
            bot: false,
            state: verdict.into(),
            commit: Some(head),
            body: review.note.map(str::to_string),
            submitted_at: Some(Utc::now().to_rfc3339()),
        };
        state.reviews.entry(number).or_default().push(sent.clone());
        state.change(number, |_| {});
        Ok(sent)
    }

    async fn merge(
        &self,
        _: &str,
        _: &str,
        number: i64,
        how: MergeHow,
        head: &str,
    ) -> Result<Option<String>> {
        let mut state = self.called("merge");
        if state.pull("merge", number)?.head_sha != head {
            return Err(refusal("merge", 409, "Head branch was modified"));
        }
        state.merges.push((number, how, head.to_string()));
        state.change(number, |pull| {
            let now = Utc::now().to_rfc3339();
            pull.merged = true;
            pull.state = "closed".into();
            pull.merged_at = Some(now.clone());
            pull.closed_at = Some(now);
            pull.merge_commit_sha = Some(MERGE.into());
        });
        Ok(Some(MERGE.to_string()))
    }

    async fn update_branch(&self, _: &str, _: &str, _: i64, _: &str) -> Result<()> {
        self.refuse("update_branch")
    }

    async fn branch_exists(&self, _: &str, _: &str, _: &str) -> Result<bool> {
        self.log("branch_exists");
        Ok(true)
    }

    async fn delete_branch(&self, _: &str, _: &str, _: &str) -> Result<()> {
        self.log("delete_branch");
        Ok(())
    }

    async fn failed_ci_runs(&self, _: &str, _: &str, _: &str) -> Result<Vec<FailedRun>> {
        self.refuse("failed_ci_runs")
    }

    async fn ci_run(&self, _: &str, _: &str, _: i64) -> Result<CiRun> {
        self.refuse("ci_run")
    }

    async fn rerun_failed(&self, _: &str, _: &str, _: i64) -> Result<()> {
        self.refuse("rerun_failed")
    }

    fn reviewer_requests(&self) -> Option<&dyn ReviewerRequests> {
        self.state().probes.push("reviewer_requests");
        None
    }

    fn check_details(&self) -> Option<&dyn CheckDetails> {
        self.state().probes.push("check_details");
        None
    }

    fn issues(&self) -> Option<&dyn HubIssues> {
        self.state().probes.push("issues");
        self.has_issues().then_some(self as &dyn HubIssues)
    }
}
