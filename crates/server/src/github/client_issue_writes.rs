//! What [`Github`] writes to a repository's issues, and its milestones.

use super::client::{Github, MAX_PAGES};
use super::read::{has_number, issue_comment_of, issue_of, milestone_of};
use crate::hub::{CloseAs, HubIssue, HubIssueComment, HubMilestone, IssueChange, NewIssue};
use anyhow::{anyhow, Result};
use reqwest::Method;
use serde_json::{json, Map, Value};

impl Github {
    /// Files an issue.
    pub async fn create_issue(
        &self,
        owner: &str,
        repo: &str,
        issue: &NewIssue<'_>,
    ) -> Result<HubIssue> {
        let mut body = json!({"title": issue.title, "body": issue.body});
        if let Some(milestone) = issue.milestone {
            body["milestone"] = json!(milestone);
        }
        let path = format!("/repos/{owner}/{repo}/issues");
        let created = self.send(Method::POST, &path, &[], Some(&body)).await?;
        Ok(issue_of(&numbered(created, "the new issue")?))
    }

    /// Changes the given fields of an issue.
    pub async fn change_issue(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
        change: &IssueChange<'_>,
    ) -> Result<HubIssue> {
        let path = format!("/repos/{owner}/{repo}/issues/{number}");
        let body = fields_of(change);
        let changed = self.send(Method::PATCH, &path, &[], Some(&body)).await?;
        Ok(issue_of(&numbered(changed, "the changed issue")?))
    }

    /// Writes a comment on an issue.
    pub async fn comment_on_issue(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
        body: &str,
    ) -> Result<HubIssueComment> {
        let path = format!("/repos/{owner}/{repo}/issues/{number}/comments");
        let body = json!({"body": body});
        let written = self.send(Method::POST, &path, &[], Some(&body)).await?;
        issue_comment_of(&written)
            .ok_or_else(|| anyhow!("GitHub answered the new comment without its issue"))
    }

    /// The repository's milestones, open and closed.
    pub async fn milestones(&self, owner: &str, repo: &str) -> Result<Vec<HubMilestone>> {
        let listed = self
            .list(
                &format!("/repos/{owner}/{repo}/milestones"),
                &[("state", "all".to_string())],
                None,
                MAX_PAGES,
            )
            .await?;
        Ok(listed
            .iter()
            .filter(|milestone| has_number(milestone))
            .map(milestone_of)
            .collect())
    }

    /// Opens a milestone. GitHub refuses a title another one holds.
    pub async fn create_milestone(
        &self,
        owner: &str,
        repo: &str,
        title: &str,
    ) -> Result<HubMilestone> {
        let path = format!("/repos/{owner}/{repo}/milestones");
        let body = json!({"title": title});
        let created = self.send(Method::POST, &path, &[], Some(&body)).await?;
        Ok(milestone_of(&numbered(created, "the new milestone")?))
    }

    /// Gives a milestone a new title. GitHub refuses one another holds.
    pub async fn rename_milestone(
        &self,
        owner: &str,
        repo: &str,
        number: i64,
        title: &str,
    ) -> Result<HubMilestone> {
        let path = format!("/repos/{owner}/{repo}/milestones/{number}");
        let body = json!({"title": title});
        let renamed = self.send(Method::PATCH, &path, &[], Some(&body)).await?;
        Ok(milestone_of(&numbered(renamed, "the renamed milestone")?))
    }
}

/// The body of a change: only the fields given, since GitHub reads a `null`
/// milestone as "take it off".
fn fields_of(change: &IssueChange<'_>) -> Value {
    let mut fields = Map::new();
    if let Some(title) = change.title {
        fields.insert("title".into(), json!(title));
    }
    if let Some(body) = change.body {
        fields.insert("body".into(), json!(body));
    }
    if let Some(milestone) = change.milestone {
        fields.insert("milestone".into(), json!(milestone));
    }
    if let Some(reason) = change.close {
        let reason = match reason {
            CloseAs::Completed => "completed",
            CloseAs::NotPlanned => "not_planned",
        };
        fields.insert("state".into(), json!("closed"));
        fields.insert("state_reason".into(), json!(reason));
    }
    Value::Object(fields)
}

/// The answer to a write, when it names a number. The readers would read a
/// missing one as 0, and a caller would keep a link to an issue 0.
fn numbered(answer: Value, what: &str) -> Result<Value> {
    if has_number(&answer) {
        Ok(answer)
    } else {
        Err(anyhow!("GitHub answered {what} without a number"))
    }
}
