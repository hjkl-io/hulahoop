//! What [`Github`] asks about the comments on a pull request's lines.

use super::client::Github;
use super::client_pulls::graphql_url;
use super::read::{line_comment_of, rest_comments, thread_comments};
use crate::hub::HubLineComment;
use anyhow::{bail, Result};
use hulahoop_core::runspec::ReviewCommentInput;

impl Github {
    /// Line comments on the diff, oldest first, also those whose line is gone.
    pub async fn review_comments(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
    ) -> Result<Vec<HubLineComment>> {
        let comments = self.line_comments(owner, repo, number).await?;
        Ok(comments.iter().map(line_comment_of).collect())
    }

    /// Unresolved review comments. GraphQL knows what is resolved; if it fails the
    /// REST comments that still point at a line stand in, resolved or not.
    pub async fn unresolved_comments(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
    ) -> Result<Vec<ReviewCommentInput>> {
        match self.review_threads(owner, repo, number).await {
            Ok(threads) => Ok(thread_comments(&threads)),
            Err(error) => {
                tracing::warn!("review threads of #{number} unreadable, using comments: {error:#}");
                let comments = self.line_comments(owner, repo, number).await?;
                Ok(rest_comments(&comments))
            }
        }
    }

    /// Line comments as GitHub sends them, oldest first.
    async fn line_comments(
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

    /// The pull request's review threads with their comments, resolved or not.
    /// REST has no resolved flag, so this goes through GraphQL.
    async fn review_threads(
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
}
