//! What [`Github`] asks about a pull request: its files, reviews, checks,
//! merge and branch.

use super::client::{Github, GithubError, MAX_PAGES, PAGE_SIZE};
use anyhow::{bail, Result};

/// What GitHub says about a pull request's merge.
#[derive(Debug, Clone)]
pub struct MergeState {
    pub merged: bool,
    pub merge_commit_sha: Option<String>,
    pub merged_at: Option<String>,
    pub state: String,
}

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
    ) -> Result<Vec<serde_json::Value>> {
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
        Ok(body.as_array().cloned().unwrap_or_default())
    }

    /// Every open pull request, however many pages that takes (up to the cap).
    pub async fn open_pulls(&self, owner: &str, repo: &str) -> Result<Vec<serde_json::Value>> {
        self.list(
            &format!("/repos/{owner}/{repo}/pulls"),
            &[
                ("state", "open".to_string()),
                ("sort", "updated".to_string()),
                ("direction", "desc".to_string()),
            ],
            None,
            MAX_PAGES,
        )
        .await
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

    pub async fn pull(&self, owner: &str, repo: &str, number: i64) -> Result<serde_json::Value> {
        self.get(&format!("/repos/{owner}/{repo}/pulls/{number}"), &[])
            .await
    }

    /// The changed files with their unified hunks. GitHub leaves `patch` out for
    /// binary files and very large ones.
    pub async fn pull_files(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
    ) -> Result<Vec<serde_json::Value>> {
        self.list(
            &format!("/repos/{owner}/{repo}/pulls/{number}/files"),
            &[],
            None,
            MAX_PAGES,
        )
        .await
    }

    /// Submitted reviews, oldest first.
    pub async fn reviews(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
    ) -> Result<Vec<serde_json::Value>> {
        self.list(
            &format!("/repos/{owner}/{repo}/pulls/{number}/reviews"),
            &[],
            None,
            10,
        )
        .await
    }

    /// Line comments on the diff, oldest first.
    pub async fn review_comments(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
    ) -> Result<Vec<serde_json::Value>> {
        self.list(
            &format!("/repos/{owner}/{repo}/pulls/{number}/comments"),
            &[],
            None,
            10,
        )
        .await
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

    /// The check runs reported against a commit.
    pub async fn check_runs(
        &self,
        owner: &str,
        repo: &str,
        sha: &str,
    ) -> Result<Vec<serde_json::Value>> {
        self.list(
            &format!("/repos/{owner}/{repo}/commits/{sha}/check-runs"),
            &[],
            Some("check_runs"),
            5,
        )
        .await
    }

    /// What a check run reported line by line, such as a code scanning rule and
    /// its message.
    pub async fn check_run_annotations(
        &self,
        owner: &str,
        repo: &str,
        check_run_id: i64,
    ) -> Result<Vec<serde_json::Value>> {
        self.list(
            &format!("/repos/{owner}/{repo}/check-runs/{check_run_id}/annotations"),
            &[],
            None,
            2,
        )
        .await
    }

    /// The pull request's review threads with their comments, resolved or not.
    /// REST has no resolved flag, so this goes through GraphQL.
    pub async fn review_threads(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
    ) -> Result<Vec<serde_json::Value>> {
        const QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { \
            repository(owner: $owner, name: $name) { pullRequest(number: $number) { \
            reviewThreads(first: 100) { nodes { isResolved isOutdated comments(first: 20) { \
            nodes { author { login } body path line originalLine url } } } } } } }";
        let body = serde_json::json!({
            "query": QUERY,
            "variables": { "owner": owner, "name": repo, "number": number },
        });
        let answer = self
            .send(
                reqwest::Method::POST,
                &graphql_url(&self.base),
                &[],
                Some(&body),
            )
            .await?;
        if let Some(errors) = answer["errors"].as_array().filter(|e| !e.is_empty()) {
            bail!(
                "GitHub GraphQL refused the review threads: {}",
                errors[0]["message"]
            );
        }
        Ok(
            answer["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"]
                .as_array()
                .cloned()
                .unwrap_or_default(),
        )
    }

    /// The older commit-status API, folded into one state by GitHub. A commit
    /// nobody reported on answers `pending` with no statuses at all.
    pub async fn combined_status(
        &self,
        owner: &str,
        repo: &str,
        sha: &str,
    ) -> Result<serde_json::Value> {
        self.get(
            &format!("/repos/{owner}/{repo}/commits/{sha}/status"),
            &[("per_page", PAGE_SIZE.to_string())],
        )
        .await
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
    ) -> Result<serde_json::Value> {
        let mut payload = serde_json::json!({ "event": event, "comments": comments });
        if let Some(body) = body.filter(|b| !b.trim().is_empty()) {
            payload["body"] = serde_json::Value::String(body.to_string());
        }
        self.send(
            reqwest::Method::POST,
            &format!("/repos/{owner}/{repo}/pulls/{number}/reviews"),
            &[],
            Some(&payload),
        )
        .await
    }

    /// Merges on GitHub. `method` is `merge`, `squash` or `rebase`. `sha` pins
    /// the merge to the head the person reviewed: GitHub answers 409 instead of
    /// merging commits pushed after they looked.
    pub async fn merge(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
        method: &str,
        sha: &str,
    ) -> Result<serde_json::Value> {
        self.send(
            reqwest::Method::PUT,
            &format!("/repos/{owner}/{repo}/pulls/{number}/merge"),
            &[],
            Some(&serde_json::json!({ "merge_method": method, "sha": sha })),
        )
        .await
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
            Err(error) if GithubError::of(&error).and_then(|e| e.status) == Some(404) => Ok(false),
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

/// GitHub's answer to deleting a branch that is not there: a 404, or a 422
/// saying the reference does not exist. Any other refusal, such as a
/// protected branch, is a real one.
fn branch_already_gone(error: &anyhow::Error) -> bool {
    let Some(error) = GithubError::of(error) else {
        return false;
    };
    match error.status {
        Some(404) => true,
        Some(422) => error.message.contains("Reference does not exist"),
        _ => false,
    }
}
