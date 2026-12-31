//! A pull request's detail, from what was read on GitHub to what the app shows.

use anyhow::Result;
use async_graphql::ID;
use chrono::Utc;
use uuid::Uuid;

use super::detail::{DetailRead, Fresh};
use super::reading::parse_time;
use super::{
    CheckRun, DiffSide, MergeMethod, PullRequestComment, PullRequestDetail, PullRequestFile,
    PullRequestReview,
};
use crate::engine::Engine;
use crate::hub::{HubCheck, HubFile, HubLineComment, HubReview};
use crate::services::PullRequestService;

impl Engine {
    /// The detail of what `read` holds, with the repository's preselected
    /// merge method and the comments still pending in Hulahoop.
    pub(super) async fn detail_out(
        &self,
        repo_id: Uuid,
        number: i64,
        read: DetailRead,
        login: Option<&str>,
        can_delete_branch: bool,
    ) -> Result<PullRequestDetail> {
        let last_merge_method = PullRequestService::new(&self.db)
            .last_merge_method(repo_id)
            .await?;
        let pending = self.pending_comments(repo_id, number, login).await?;
        Ok(detail_of(
            read,
            last_merge_method,
            pending,
            can_delete_branch,
        ))
    }
}

/// The detail the app shows for `read`: GitHub's line comments followed by
/// `pending`, the checks, the files, the reviews and the gate.
pub(super) fn detail_of(
    read: DetailRead,
    last_merge_method: Option<String>,
    pending: Vec<PullRequestComment>,
    can_delete_branch: bool,
) -> PullRequestDetail {
    let DetailRead {
        fresh,
        files,
        comments,
    } = read;
    let Fresh {
        pull,
        reviews,
        checks,
        merge_methods,
        pull_request,
        gate,
    } = fresh;
    let mut all_comments: Vec<PullRequestComment> = comments
        .into_iter()
        // A comment whose line is gone from the current diff (`line` is null:
        // it is outdated) would land on whatever line now carries its old
        // number, so it is left to GitHub's own conversation view.
        .filter(|comment| comment.line.is_some())
        .map(comment_out)
        .collect();
    all_comments.extend(pending);
    PullRequestDetail {
        pull_request,
        body: pull.body,
        files: files.into_iter().map(file_out).collect(),
        comments: all_comments,
        reviews: reviews
            .iter()
            .filter(|review| review.state != "PENDING")
            .map(review_out)
            .collect(),
        checks: checks.checks.into_iter().map(check_out).collect(),
        merge_methods,
        last_merge_method: last_merge_method.as_deref().and_then(MergeMethod::parse),
        can_review: gate.can_review,
        review_blocked_reason: gate.review_blocked_reason,
        can_approve: gate.can_approve,
        approve_blocked_reason: gate.approve_blocked_reason,
        can_merge: gate.can_merge,
        merge_blocked_reason: gate.merge_blocked_reason,
        can_delete_branch,
    }
}

fn comment_out(comment: HubLineComment) -> PullRequestComment {
    PullRequestComment {
        id: ID(comment.id),
        path: comment.path,
        line: comment.line.unwrap_or(0),
        side: DiffSide::parse(&comment.side),
        body: comment.body,
        author_login: comment.author,
        created_at: parse_time(comment.created_at.as_deref()).unwrap_or_else(Utc::now),
        pending: false,
        only_in_hulahoop: false,
    }
}

fn check_out(check: HubCheck) -> CheckRun {
    CheckRun {
        name: check.name,
        status: check.status,
        conclusion: check.conclusion,
        url: check.url,
    }
}

fn file_out(file: HubFile) -> PullRequestFile {
    PullRequestFile {
        path: file.path,
        previous_path: file.previous_path,
        status: file.status,
        additions: file.additions,
        deletions: file.deletions,
        patch: file.patch,
    }
}

fn review_out(review: &HubReview) -> PullRequestReview {
    PullRequestReview {
        author_login: review.author.clone(),
        state: review.state.clone(),
        body: review.body.clone(),
        submitted_at: parse_time(review.submitted_at.as_deref()),
    }
}
