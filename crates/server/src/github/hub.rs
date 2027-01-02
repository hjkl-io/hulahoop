//! [`Github`] as a [`Hub`]. Each method is one call to the client's own, named
//! through the type: `self.pull(…)` would read as the trait method calling
//! itself.

use super::Github;
use crate::hub::{
    CheckDetails, CiRun, FailedRun, Hub, HubAccount, HubChecks, HubFile, HubIssue, HubIssueComment,
    HubIssues, HubLineComment, HubMilestone, HubPull, HubRepoInfo, HubReview, IssueChange,
    MergeHow, NewIssue, NewReview, ReviewerRequests,
};
use anyhow::Result;
use async_trait::async_trait;
use hulahoop_core::runspec::{CheckAnnotation, ReviewCommentInput};
use serde_json::{json, Value};

#[async_trait]
impl Hub for Github {
    async fn account(&self) -> Result<HubAccount> {
        Github::user(self).await
    }

    async fn repo_info(&self, owner: &str, name: &str) -> Result<HubRepoInfo> {
        Github::repo(self, owner, name).await
    }

    async fn has_commits(&self, owner: &str, name: &str) -> Result<bool> {
        Github::has_commits(self, owner, name).await
    }

    async fn can_list_pulls(&self, owner: &str, name: &str) -> Result<()> {
        Github::can_list_pulls(self, owner, name).await
    }

    async fn recent_pulls(&self, owner: &str, name: &str) -> Result<Vec<HubPull>> {
        Github::pulls_page(self, owner, name, "all", 1).await
    }

    async fn open_pulls(&self, owner: &str, name: &str) -> Result<Vec<HubPull>> {
        Github::open_pulls(self, owner, name).await
    }

    async fn pull(&self, owner: &str, name: &str, number: i64) -> Result<HubPull> {
        Github::pull(self, owner, name, number).await
    }

    async fn files(&self, owner: &str, name: &str, number: i64) -> Result<Vec<HubFile>> {
        Github::pull_files(self, owner, name, number).await
    }

    async fn reviews(&self, owner: &str, name: &str, number: i64) -> Result<Vec<HubReview>> {
        Github::reviews(self, owner, name, number).await
    }

    async fn line_comments(
        &self,
        owner: &str,
        name: &str,
        number: i64,
    ) -> Result<Vec<HubLineComment>> {
        Github::review_comments(self, owner, name, number).await
    }

    async fn unresolved_comments(
        &self,
        owner: &str,
        name: &str,
        number: i64,
    ) -> Result<Vec<ReviewCommentInput>> {
        Github::unresolved_comments(self, owner, name, number).await
    }

    async fn checks(&self, owner: &str, name: &str, head: &str) -> Result<HubChecks> {
        Github::checks(self, owner, name, head).await
    }

    async fn behind_by(
        &self,
        owner: &str,
        name: &str,
        base: &str,
        head: &str,
    ) -> Result<Option<i64>> {
        Github::behind_by(self, owner, name, base, head).await
    }

    async fn review(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        review: &NewReview<'_>,
    ) -> Result<HubReview> {
        let event = if review.approve {
            "APPROVE"
        } else {
            "REQUEST_CHANGES"
        };
        let comments: Vec<Value> = review
            .comments
            .iter()
            .map(|c| json!({"path": c.path, "line": c.line, "side": c.side, "body": c.body}))
            .collect();
        Github::create_review(self, owner, name, number, event, review.note, &comments).await
    }

    async fn merge(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        how: MergeHow,
        head: &str,
    ) -> Result<Option<String>> {
        Github::merge(self, owner, name, number, how, head).await
    }

    async fn update_branch(&self, owner: &str, name: &str, number: i64, head: &str) -> Result<()> {
        Github::update_branch(self, owner, name, number, head).await
    }

    async fn branch_exists(&self, owner: &str, name: &str, branch: &str) -> Result<bool> {
        Github::branch_exists(self, owner, name, branch).await
    }

    async fn delete_branch(&self, owner: &str, name: &str, branch: &str) -> Result<()> {
        Github::delete_branch(self, owner, name, branch).await
    }

    async fn failed_ci_runs(&self, owner: &str, name: &str, head: &str) -> Result<Vec<FailedRun>> {
        Github::failed_workflow_runs(self, owner, name, head).await
    }

    async fn ci_run(&self, owner: &str, name: &str, id: i64) -> Result<CiRun> {
        Github::workflow_run(self, owner, name, id).await
    }

    async fn rerun_failed(&self, owner: &str, name: &str, id: i64) -> Result<()> {
        Github::rerun_failed_jobs(self, owner, name, id).await
    }

    fn reviewer_requests(&self) -> Option<&dyn ReviewerRequests> {
        Some(self)
    }

    fn check_details(&self) -> Option<&dyn CheckDetails> {
        Some(self)
    }

    fn issues(&self) -> Option<&dyn HubIssues> {
        Some(self)
    }
}

#[async_trait]
impl ReviewerRequests for Github {
    async fn request_reviewers(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        logins: &[String],
    ) -> Result<()> {
        Github::request_reviewers(self, owner, name, number, logins).await
    }
}

#[async_trait]
impl CheckDetails for Github {
    async fn check_notes(
        &self,
        owner: &str,
        name: &str,
        check: i64,
    ) -> Result<Vec<CheckAnnotation>> {
        Github::check_notes(self, owner, name, check).await
    }
}

#[async_trait]
impl HubIssues for Github {
    async fn issues_since(
        &self,
        owner: &str,
        name: &str,
        since: Option<&str>,
    ) -> Result<Vec<HubIssue>> {
        Github::issues_since(self, owner, name, since).await
    }

    async fn issue_comments_since(
        &self,
        owner: &str,
        name: &str,
        since: Option<&str>,
    ) -> Result<Vec<HubIssueComment>> {
        Github::issue_comments_since(self, owner, name, since).await
    }

    async fn create_issue(
        &self,
        owner: &str,
        name: &str,
        issue: &NewIssue<'_>,
    ) -> Result<HubIssue> {
        Github::create_issue(self, owner, name, issue).await
    }

    async fn change_issue(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        change: &IssueChange<'_>,
    ) -> Result<HubIssue> {
        Github::change_issue(self, owner, name, number, change).await
    }

    async fn comment_on_issue(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        body: &str,
    ) -> Result<HubIssueComment> {
        Github::comment_on_issue(self, owner, name, number, body).await
    }

    async fn milestones(&self, owner: &str, name: &str) -> Result<Vec<HubMilestone>> {
        Github::milestones(self, owner, name).await
    }

    async fn create_milestone(&self, owner: &str, name: &str, title: &str) -> Result<HubMilestone> {
        Github::create_milestone(self, owner, name, title).await
    }

    async fn rename_milestone(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        title: &str,
    ) -> Result<HubMilestone> {
        Github::rename_milestone(self, owner, name, number, title).await
    }
}
