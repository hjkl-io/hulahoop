//! A repository's issues, their comments and its milestones, in the hub's
//! neutral shapes, and the optional trait a hub that has them is reached through.

use super::{HubUser, IssueChange, NewIssue};
use anyhow::Result;
use async_trait::async_trait;

/// An issue as a hub reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubIssue {
    /// The issue's number in its repository.
    pub number: i64,
    /// Its title.
    pub title: String,
    /// Its text; `None` when it holds no text.
    pub body: Option<String>,
    /// The page a person opens.
    pub url: String,
    /// `open` or `closed`.
    pub state: String,
    /// Who filed it.
    pub author: HubUser,
    /// When it was filed: RFC 3339, the hub's own text.
    pub created_at: Option<String>,
    /// When it last changed: RFC 3339, the hub's own text.
    pub updated_at: Option<String>,
    /// The number of the milestone it is in.
    pub milestone: Option<i64>,
}

/// A milestone issues are grouped in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubMilestone {
    /// The milestone's number in its repository.
    pub number: i64,
    /// Its title.
    pub title: String,
    /// The page a person opens.
    pub url: String,
    /// `open` or `closed`.
    pub state: String,
}

/// A comment on an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubIssueComment {
    /// The hub's name, a hyphen and the hub's own id, such as `github-812`.
    pub id: String,
    /// The number of the issue it is on.
    pub issue_number: i64,
    /// Its text.
    pub body: String,
    /// Who wrote it.
    pub author: HubUser,
    /// When it was written: RFC 3339, the hub's own text.
    pub created_at: Option<String>,
    /// When it last changed: RFC 3339, the hub's own text.
    pub updated_at: Option<String>,
}

/// A hub that has issues, and milestones to group them in. A caller that stops
/// part-way through what `issues_since` or `issue_comments_since` answered
/// carries on from the last entry it handled, which is why both come least
/// recently changed first and may be cut short at the end.
#[async_trait]
pub trait HubIssues: Send + Sync {
    /// The issues changed at or after `since`, or all of them for `None`,
    /// least recently changed first. Never a pull request.
    async fn issues_since(
        &self,
        owner: &str,
        name: &str,
        since: Option<&str>,
    ) -> Result<Vec<HubIssue>>;
    /// The comments changed at or after `since`, or all of them for `None`,
    /// least recently changed first. May include comments on pull requests.
    async fn issue_comments_since(
        &self,
        owner: &str,
        name: &str,
        since: Option<&str>,
    ) -> Result<Vec<HubIssueComment>>;
    /// Files an open issue and answers it as the hub holds it.
    async fn create_issue(&self, owner: &str, name: &str, issue: &NewIssue<'_>)
        -> Result<HubIssue>;
    /// Changes an issue and answers it as it is now. A field that is not given
    /// stays as it is.
    async fn change_issue(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        change: &IssueChange<'_>,
    ) -> Result<HubIssue>;
    /// Writes a comment on an issue as the login the hub is reached with, and
    /// answers it.
    async fn comment_on_issue(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        body: &str,
    ) -> Result<HubIssueComment>;
    /// The repository's milestones, open and closed.
    async fn milestones(&self, owner: &str, name: &str) -> Result<Vec<HubMilestone>>;
    /// Opens a milestone. The hub refuses a title another milestone holds.
    async fn create_milestone(&self, owner: &str, name: &str, title: &str) -> Result<HubMilestone>;
    /// Gives a milestone a new title. The hub refuses one another milestone
    /// holds.
    async fn rename_milestone(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        title: &str,
    ) -> Result<HubMilestone>;
}
