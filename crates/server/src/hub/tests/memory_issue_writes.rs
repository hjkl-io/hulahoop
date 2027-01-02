//! How the memory hub answers a caller that writes its issues, and how a test
//! has those writes refused.

use super::memory::{refusal, MemoryHub, BOT};
use super::memory_issues::{user, Issues};
use crate::hub::{CloseAs, HubIssue, HubIssueComment, IssueChange, NewIssue};
use anyhow::Result;

impl Issues {
    /// Refuses a milestone the hub does not hold.
    fn check_milestone(&self, method: &str, milestone: Option<i64>) -> Result<()> {
        let held = |number| self.milestones.iter().any(|held| held.number == number);
        if milestone.is_none_or(held) {
            Ok(())
        } else {
            Err(refusal(method, 422, "Validation Failed"))
        }
    }

    /// Refuses a title a test has refused.
    fn check_title(&self, method: &str, title: Option<&str>) -> Result<()> {
        let refused = |title| self.refused_titles.iter().any(|held| held == title);
        if title.is_some_and(refused) {
            Err(refusal(method, 422, "Validation Failed"))
        } else {
            Ok(())
        }
    }
}

impl MemoryHub {
    /// Refuses every write of issues and milestones with `status`, until
    /// `None`. Reads still answer.
    pub(crate) fn refuse_issue_writes(&self, status: Option<u16>) {
        self.held_issues().write_refusal = status;
    }

    /// From now on an issue cannot be given this title, when it is filed or
    /// later. Every other write goes through.
    pub(crate) fn refuse_issue_titled(&self, title: &str) {
        self.held_issues().refused_titles.push(title.into());
    }

    /// Somebody edits the issue the next `change_issue` is for, after the
    /// server read it and just before the change is taken.
    pub(crate) fn interrupt_next_change(&self, edit: impl FnOnce(&mut HubIssue) + Send + 'static) {
        self.held_issues().interruption = Some(Box::new(edit));
    }

    /// From now on Hulahoop's login says it may not write issues. A write that
    /// is sent anyway still goes through.
    pub(crate) fn deny_issue_writes(&self) {
        self.held_issues().writes_denied = true;
    }

    /// Hulahoop's login may write issues again.
    pub(crate) fn allow_issue_writes(&self) {
        self.held_issues().writes_denied = false;
    }

    /// The reason the write that closed the issue gave. None for an open issue
    /// and for one somebody closed on the hub.
    pub(crate) fn closed_as(&self, number: i64) -> Option<CloseAs> {
        self.held_issues().closed_as.get(&number).copied()
    }

    pub(super) fn denies_issue_writes(&self) -> bool {
        self.held_issues().writes_denied
    }

    /// The issue as the hub holds it.
    pub(crate) fn issue(&self, number: i64) -> HubIssue {
        let held = self.held_issues();
        held.issues.get(&number).expect("no such issue").clone()
    }

    /// Logs a write, and fails it while writes are refused.
    pub(super) fn written(&self, method: &'static str) -> Result<()> {
        self.log(method);
        match self.held_issues().write_refusal {
            Some(status) => Err(refusal(method, status, "Forbidden")),
            None => Ok(()),
        }
    }

    pub(super) fn create_issue(&self, new: &NewIssue<'_>) -> Result<HubIssue> {
        self.written("create_issue")?;
        // Issues and pull requests share their numbers, as on GitHub.
        let last_pull = self.last_pull();
        let mut held = self.held_issues();
        held.check_title("create_issue", Some(new.title))?;
        held.check_milestone("create_issue", new.milestone)?;
        let last_issue = held.issues.keys().copied().max().unwrap_or_default();
        let number = last_pull.max(last_issue) + 1;
        let now = held.stamp();
        let issue = HubIssue {
            number,
            title: new.title.into(),
            body: text(new.body),
            url: format!("memory://acme/widgets/issues/{number}"),
            state: "open".into(),
            author: user(BOT),
            created_at: Some(now.clone()),
            updated_at: Some(now),
            milestone: new.milestone,
        };
        held.issues.insert(number, issue.clone());
        Ok(issue)
    }

    pub(super) fn change_issue(&self, number: i64, change: &IssueChange<'_>) -> Result<HubIssue> {
        self.written("change_issue")?;
        let mut held = self.held_issues();
        if !held.issues.contains_key(&number) {
            return Err(refusal("change_issue", 404, "Not Found"));
        }
        if let Some(edit) = held.interruption.take() {
            held.change(number, edit);
        }
        held.check_title("change_issue", change.title)?;
        held.check_milestone("change_issue", change.milestone.flatten())?;
        held.change(number, |issue| {
            if let Some(title) = change.title {
                issue.title = title.into();
            }
            if let Some(body) = change.body {
                issue.body = text(body);
            }
            if let Some(milestone) = change.milestone {
                issue.milestone = milestone;
            }
            if change.close.is_some() {
                issue.state = "closed".into();
            }
        });
        if let Some(reason) = change.close {
            held.closed_as.insert(number, reason);
        }
        Ok(held.issues[&number].clone())
    }

    /// The server's own comment on an issue, which changes the issue too. What
    /// a test writes on the hub goes through `comment_on_issue`.
    pub(super) fn write_comment(&self, number: i64, body: &str) -> Result<HubIssueComment> {
        self.written("comment_on_issue")?;
        let mut held = self.held_issues();
        if !held.issues.contains_key(&number) {
            return Err(refusal("comment_on_issue", 404, "Not Found"));
        }
        let now = held.change(number, |_| {});
        held.say(number, body, BOT, now);
        Ok(held.comments.last().expect("it was just stored").clone())
    }
}

/// An issue's text as a hub answers it: `None` when it holds only blanks.
fn text(body: &str) -> Option<String> {
    (!body.trim().is_empty()).then(|| body.to_string())
}
