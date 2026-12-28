//! A pull request's detail, from what was read on GitHub to what the app shows.

use anyhow::Result;
use async_graphql::ID;
use chrono::Utc;
use serde_json::Value;
use uuid::Uuid;

use super::detail::{DetailRead, Fresh};
use super::reading::{non_empty, parse_time};
use super::{
    CheckRun, DiffSide, MergeMethod, PullRequestComment, PullRequestDetail, PullRequestFile,
    PullRequestReview,
};
use crate::engine::Engine;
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
        runs,
        combined,
        merge_methods,
        pull_request,
        gate,
    } = fresh;
    let mut all_comments: Vec<PullRequestComment> = comments
        .iter()
        // A comment whose line is gone from the current diff (`line` is null:
        // it is outdated) would land on whatever line now carries its old
        // number, so it is left to GitHub's own conversation view.
        .filter(|comment| comment["line"].as_i64().is_some())
        .map(comment_out)
        .collect();
    all_comments.extend(pending);
    PullRequestDetail {
        pull_request,
        body: non_empty(&pull["body"]),
        files: files.iter().map(file_out).collect(),
        comments: all_comments,
        reviews: reviews
            .iter()
            .filter(|review| review["state"].as_str() != Some("PENDING"))
            .map(review_out)
            .collect(),
        checks: checks_out(&runs, &combined),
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

fn comment_out(comment: &Value) -> PullRequestComment {
    PullRequestComment {
        id: ID(format!(
            "github-{}",
            comment["id"].as_i64().unwrap_or_default()
        )),
        path: comment["path"].as_str().unwrap_or_default().to_string(),
        line: comment["line"].as_i64().unwrap_or(0),
        side: DiffSide::parse(comment["side"].as_str().unwrap_or("RIGHT")),
        body: comment["body"].as_str().unwrap_or_default().to_string(),
        author_login: comment["user"]["login"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        created_at: parse_time(&comment["created_at"]).unwrap_or_else(Utc::now),
        pending: false,
        only_in_hulahoop: false,
    }
}

/// Check runs, then commit statuses read as checks too: one that is pending is
/// still running, any other has settled with its state as the conclusion.
fn checks_out(runs: &[Value], combined: &Value) -> Vec<CheckRun> {
    let mut checks: Vec<CheckRun> = runs
        .iter()
        .map(|run| CheckRun {
            name: run["name"].as_str().unwrap_or_default().to_string(),
            status: run["status"].as_str().unwrap_or_default().to_string(),
            conclusion: non_empty(&run["conclusion"]),
            url: non_empty(&run["html_url"]),
        })
        .collect();
    for status in combined["statuses"].as_array().into_iter().flatten() {
        let state = status["state"].as_str().unwrap_or_default();
        checks.push(CheckRun {
            name: status["context"].as_str().unwrap_or_default().to_string(),
            status: if state == "pending" {
                "in_progress".to_string()
            } else {
                "completed".to_string()
            },
            conclusion: (state != "pending").then(|| state.to_string()),
            url: non_empty(&status["target_url"]),
        });
    }
    checks
}

fn file_out(file: &Value) -> PullRequestFile {
    PullRequestFile {
        path: file["filename"].as_str().unwrap_or_default().to_string(),
        previous_path: non_empty(&file["previous_filename"]),
        status: file["status"].as_str().unwrap_or_default().to_string(),
        additions: file["additions"].as_i64().unwrap_or_default(),
        deletions: file["deletions"].as_i64().unwrap_or_default(),
        patch: file["patch"].as_str().map(str::to_string),
    }
}

fn review_out(review: &Value) -> PullRequestReview {
    PullRequestReview {
        author_login: review["user"]["login"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        state: review["state"].as_str().unwrap_or_default().to_string(),
        body: non_empty(&review["body"]),
        submitted_at: parse_time(&review["submitted_at"]),
    }
}
