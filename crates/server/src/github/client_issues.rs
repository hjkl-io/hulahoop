//! What [`Github`] asks about a repository's issues and their comments.

use super::client::{Github, MAX_PAGES};
use super::read::{has_number, issue_comment_of, issue_of};
use crate::hub::{HubIssue, HubIssueComment};
use anyhow::Result;

impl Github {
    /// The issues changed at or after `since`, least recently changed first,
    /// without the pull requests GitHub lists among them.
    pub async fn issues_since(
        &self,
        owner: &str,
        repo: &str,
        since: Option<&str>,
    ) -> Result<Vec<HubIssue>> {
        let listed = self
            .list(
                &format!("/repos/{owner}/{repo}/issues"),
                &changed_since(&[("state", "all")], since),
                None,
                MAX_PAGES,
            )
            .await?;
        Ok(listed
            .iter()
            .filter(|issue| issue["pull_request"].is_null() && has_number(issue))
            .map(issue_of)
            .collect())
    }

    /// The issue comments changed at or after `since`, least recently changed
    /// first, those on pull requests included.
    pub async fn issue_comments_since(
        &self,
        owner: &str,
        repo: &str,
        since: Option<&str>,
    ) -> Result<Vec<HubIssueComment>> {
        let listed = self
            .list(
                &format!("/repos/{owner}/{repo}/issues/comments"),
                &changed_since(&[], since),
                None,
                MAX_PAGES,
            )
            .await?;
        Ok(listed.iter().filter_map(issue_comment_of).collect())
    }
}

/// The query for what changed at or after `since`, least recently changed
/// first, after the `fixed` part of it.
fn changed_since(
    fixed: &[(&'static str, &str)],
    since: Option<&str>,
) -> Vec<(&'static str, String)> {
    fixed
        .iter()
        .copied()
        .chain([("sort", "updated"), ("direction", "asc")])
        .chain(since.map(|since| ("since", since)))
        .map(|(key, value)| (key, value.to_string()))
        .collect()
}
