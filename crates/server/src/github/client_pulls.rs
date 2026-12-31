//! What [`Github`] asks about a pull request: its files, reviews, merge
//! and branch.

use super::client::{Github, MAX_PAGES, PAGE_SIZE};
use super::read::{file_of, has_number, pull_of, review_of};
use crate::hub::{HubError, HubFile, HubPull, HubReview, MergeHow};
use anyhow::{bail, Result};
use serde_json::Value;

/// Where GraphQL lives for a REST base: GitHub Enterprise serves REST under
/// `/api/v3` and GraphQL beside it at `/api/graphql`.
pub(super) fn graphql_url(base: &str) -> String {
    match base.strip_suffix("/api/v3") {
        Some(root) => format!("{root}/api/graphql"),
        None => format!("{base}/graphql"),
    }
}

impl Github {
    /// One page of pull requests, newest update first.
    pub async fn pulls_page(
        &self,
        owner: &str,
        repo: &str,
        state: &str,
        page: usize,
    ) -> Result<Vec<HubPull>> {
        let body = self
            .get(
                &format!("/repos/{owner}/{repo}/pulls"),
                &[
                    ("state", state.to_string()),
                    ("sort", "updated".to_string()),
                    ("direction", "desc".to_string()),
                    ("per_page", PAGE_SIZE.to_string()),
                    ("page", page.to_string()),
                ],
            )
            .await?;
        Ok(numbered(
            body.as_array().map(Vec::as_slice).unwrap_or_default(),
        ))
    }

    /// Every open pull request, however many pages that takes (up to the cap).
    pub async fn open_pulls(&self, owner: &str, repo: &str) -> Result<Vec<HubPull>> {
        let listed = self
            .list(
                &format!("/repos/{owner}/{repo}/pulls"),
                &[
                    ("state", "open".to_string()),
                    ("sort", "updated".to_string()),
                    ("direction", "desc".to_string()),
                ],
                None,
                MAX_PAGES,
            )
            .await?;
        Ok(numbered(&listed))
    }

    /// Whether the token may list pull requests at all. A fine-grained token can
    /// see a repository and still have no access to its pull requests, so this is
    /// asked separately, with the smallest page GitHub serves.
    pub async fn can_list_pulls(&self, owner: &str, repo: &str) -> Result<()> {
        self.get(
            &format!("/repos/{owner}/{repo}/pulls"),
            &[("per_page", "1".to_string())],
        )
        .await
        .map(|_| ())
    }

    /// One pull request read alone, which carries its conflict answer and
    /// line counts.
    pub async fn pull(&self, owner: &str, repo: &str, number: i64) -> Result<HubPull> {
        let pull = self
            .get(&format!("/repos/{owner}/{repo}/pulls/{number}"), &[])
            .await?;
        if !has_number(&pull) {
            bail!("GitHub sent a pull request without a number");
        }
        Ok(pull_of(&pull))
    }

    /// The changed files with their unified hunks. GitHub leaves `patch` out for
    /// binary files and very large ones.
    pub async fn pull_files(&self, owner: &str, repo: &str, number: i64) -> Result<Vec<HubFile>> {
        let files = self
            .list(
                &format!("/repos/{owner}/{repo}/pulls/{number}/files"),
                &[],
                None,
                MAX_PAGES,
            )
            .await?;
        Ok(files.iter().map(file_of).collect())
    }

    /// Submitted reviews, oldest first.
    pub async fn reviews(&self, owner: &str, repo: &str, number: i64) -> Result<Vec<HubReview>> {
        let reviews = self
            .list(
                &format!("/repos/{owner}/{repo}/pulls/{number}/reviews"),
                &[],
                None,
                10,
            )
            .await?;
        Ok(reviews.iter().map(review_of).collect())
    }

    /// The people still asked to review: `{ users: [...], teams: [...] }`.
    pub async fn requested_reviewers(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
    ) -> Result<serde_json::Value> {
        self.get(
            &format!("/repos/{owner}/{repo}/pulls/{number}/requested_reviewers"),
            &[],
        )
        .await
    }

    /// Asks these people to review the pull request again.
    pub async fn request_reviewers(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
        logins: &[String],
    ) -> Result<()> {
        self.send(
            reqwest::Method::POST,
            &format!("/repos/{owner}/{repo}/pulls/{number}/requested_reviewers"),
            &[],
            Some(&serde_json::json!({ "reviewers": logins })),
        )
        .await?;
        Ok(())
    }

    /// Submits a review with its line comments in one call, so GitHub shows
    /// them together and nothing is half-sent.
    pub async fn create_review(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
        event: &str,
        body: Option<&str>,
        comments: &[serde_json::Value],
    ) -> Result<HubReview> {
        let mut payload = serde_json::json!({ "event": event, "comments": comments });
        if let Some(body) = body.filter(|b| !b.trim().is_empty()) {
            payload["body"] = serde_json::Value::String(body.to_string());
        }
        let review = self
            .send(
                reqwest::Method::POST,
                &format!("/repos/{owner}/{repo}/pulls/{number}/reviews"),
                &[],
                Some(&payload),
            )
            .await?;
        Ok(review_of(&review))
    }

    /// Merges on GitHub. `sha` pins the merge to the head the person reviewed:
    /// GitHub answers 409 instead of merging commits pushed after they looked.
    pub async fn merge(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
        method: MergeHow,
        sha: &str,
    ) -> Result<Option<String>> {
        let answer = self
            .send(
                reqwest::Method::PUT,
                &format!("/repos/{owner}/{repo}/pulls/{number}/merge"),
                &[],
                Some(&serde_json::json!({ "merge_method": merge_word(method), "sha": sha })),
            )
            .await?;
        Ok(answer["sha"].as_str().map(str::to_string))
    }

    /// Whether a branch is still on GitHub. The exact-match ref endpoint
    /// answers 404 once it is gone.
    pub async fn branch_exists(&self, owner: &str, repo: &str, branch: &str) -> Result<bool> {
        match self
            .get(
                &format!("/repos/{owner}/{repo}/git/ref/heads/{branch}"),
                &[],
            )
            .await
        {
            Ok(_) => Ok(true),
            Err(error) if HubError::of(&error).and_then(|e| e.status) == Some(404) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Deletes a branch, as GitHub's own button does after a merge. A branch
    /// GitHub says is already gone counts as deleted.
    pub async fn delete_branch(&self, owner: &str, repo: &str, branch: &str) -> Result<()> {
        match self
            .send(
                reqwest::Method::DELETE,
                &format!("/repos/{owner}/{repo}/git/refs/heads/{branch}"),
                &[],
                None,
            )
            .await
        {
            Err(error) if !branch_already_gone(&error) => Err(error),
            _ => Ok(()),
        }
    }
}

/// The word GitHub's merge endpoint takes.
fn merge_word(method: MergeHow) -> &'static str {
    match method {
        MergeHow::Merge => "merge",
        MergeHow::Squash => "squash",
        MergeHow::Rebase => "rebase",
    }
}

/// The pull requests of a listing that name their number; an entry without
/// one cannot be stored or read again.
fn numbered(listed: &[Value]) -> Vec<HubPull> {
    listed
        .iter()
        .filter(|pull| has_number(pull))
        .map(pull_of)
        .collect()
}

/// GitHub's answer to deleting a branch that is not there: a 404, or a 422
/// saying the reference does not exist. Any other refusal, such as a
/// protected branch, is a real one.
fn branch_already_gone(error: &anyhow::Error) -> bool {
    let Some(error) = HubError::of(error) else {
        return false;
    };
    match error.status {
        Some(404) => true,
        Some(422) => error.message.contains("Reference does not exist"),
        _ => false,
    }
}
