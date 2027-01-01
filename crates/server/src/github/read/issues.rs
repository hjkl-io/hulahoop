//! GitHub's issues, their comments and milestones read into the hub's shapes.

use super::{non_empty, optional, text, user_of};
use crate::hub::{HubIssue, HubIssueComment, HubMilestone};
use serde_json::Value;

/// An issue as GitHub sent it, in a listing or alone. Never fails: a missing field reads
/// as its default, a missing number as 0.
pub(in crate::github) fn issue_of(issue: &Value) -> HubIssue {
    HubIssue {
        number: issue["number"].as_i64().unwrap_or_default(),
        title: text(&issue["title"]),
        body: non_empty(&issue["body"]),
        url: text(&issue["html_url"]),
        state: text(&issue["state"]),
        author: user_of(&issue["user"]),
        created_at: optional(&issue["created_at"]),
        updated_at: optional(&issue["updated_at"]),
        milestone: issue["milestone"]["number"].as_i64(),
    }
}

/// A milestone as GitHub sent it. Never fails: a missing field reads as its
/// default, a missing number as 0.
pub(in crate::github) fn milestone_of(milestone: &Value) -> HubMilestone {
    HubMilestone {
        number: milestone["number"].as_i64().unwrap_or_default(),
        title: text(&milestone["title"]),
        url: text(&milestone["html_url"]),
        state: text(&milestone["state"]),
    }
}

/// A comment as GitHub sent it, or `None` when it names no issue. GitHub names
/// the issue only by its address, whose last segment is the number.
pub(in crate::github) fn issue_comment_of(comment: &Value) -> Option<HubIssueComment> {
    let issue_number = comment["issue_url"]
        .as_str()?
        .rsplit('/')
        .next()?
        .parse()
        .ok()?;
    Some(HubIssueComment {
        id: format!("github-{}", comment["id"].as_i64().unwrap_or_default()),
        issue_number,
        body: text(&comment["body"]),
        author: user_of(&comment["user"]),
        created_at: optional(&comment["created_at"]),
        updated_at: optional(&comment["updated_at"]),
    })
}
