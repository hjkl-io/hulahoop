//! The memory hub's issues and their comments: how they are kept and read, and
//! what a test does to them. They have a clock of their own
//! that never repeats, so "changed at or after" has one answer in a test.

use super::memory::{refusal, MemoryHub, BOT};
use crate::hub::{
    CloseAs, HubError, HubIssue, HubIssueComment, HubIssues, HubMilestone, HubUser, IssueChange,
    NewIssue,
};
use anyhow::{Error, Result};
use async_trait::async_trait;
use chrono::{DateTime, FixedOffset, SecondsFormat, TimeDelta, Utc};
use std::collections::{BTreeMap, HashMap};
use std::sync::MutexGuard;

/// What somebody does to an issue.
type IssueEdit = Box<dyn FnOnce(&mut HubIssue) + Send>;

/// The issues of the memory hub, their comments, its milestones, and the last
/// moment stamped.
#[derive(Default)]
pub(super) struct Issues {
    pub(super) issues: BTreeMap<i64, HubIssue>,
    pub(super) comments: Vec<HubIssueComment>,
    /// Why each issue a write closed was closed, until it is opened again.
    pub(super) closed_as: HashMap<i64, CloseAs>,
    /// In number order.
    pub(super) milestones: Vec<HubMilestone>,
    /// The number given last. One of a deleted milestone is not given again.
    pub(super) last_milestone: i64,
    last: Option<DateTime<Utc>>,
    /// Why every read is refused, while it is.
    refusal: Option<HubError>,
    /// The hub answers that it has no issues at all.
    hidden: bool,
    /// The status every write is refused with, while it is.
    pub(super) write_refusal: Option<u16>,
    /// The titles a write is refused for.
    pub(super) refused_titles: Vec<String>,
    /// The titles a milestone is refused for.
    pub(super) refused_milestones: Vec<String>,
    /// What somebody does to an issue just before its next change is taken.
    pub(super) interruption: Option<IssueEdit>,
    /// Hulahoop's login says it may not write issues.
    pub(super) writes_denied: bool,
}

impl Issues {
    /// A moment strictly later than every one before it.
    pub(super) fn stamp(&mut self) -> String {
        let now = Utc::now();
        let next = self
            .last
            .map_or(now, |last| now.max(last + TimeDelta::microseconds(1)));
        self.last = Some(next);
        next.to_rfc3339_opts(SecondsFormat::Micros, true)
    }

    /// Changes an issue, moves its `updated_at` and answers that moment.
    pub(super) fn change(&mut self, number: i64, change: impl FnOnce(&mut HubIssue)) -> String {
        let now = self.stamp();
        let issue = self.issues.get_mut(&number).expect("no such issue");
        change(issue);
        issue.updated_at = Some(now.clone());
        now
    }

    /// Stores a comment written at `now` and answers its id.
    pub(super) fn say(&mut self, number: i64, body: &str, author: &str, now: String) -> String {
        let id = format!("memory-{}", self.comments.len() + 1);
        self.comments.push(HubIssueComment {
            id: id.clone(),
            issue_number: number,
            body: body.into(),
            author: user(author),
            created_at: Some(now.clone()),
            updated_at: Some(now),
        });
        id
    }
}

impl MemoryHub {
    /// Files an open issue.
    pub(crate) fn file_issue(&self, number: i64, title: &str, body: Option<&str>, author: &str) {
        let mut held = self.held_issues();
        let now = held.stamp();
        let issue = HubIssue {
            number,
            title: title.into(),
            body: body.map(str::to_string),
            url: format!("memory://acme/widgets/issues/{number}"),
            state: "open".into(),
            author: user(author),
            created_at: Some(now.clone()),
            updated_at: Some(now),
            milestone: None,
        };
        held.issues.insert(number, issue);
    }

    /// Gives an issue a new title and text.
    pub(crate) fn edit_issue(&self, number: i64, title: &str, body: Option<&str>) {
        self.held_issues().change(number, |issue| {
            issue.title = title.into();
            issue.body = body.map(str::to_string);
        });
    }

    /// Closes an issue.
    pub(crate) fn close_issue(&self, number: i64) {
        self.held_issues()
            .change(number, |issue| issue.state = "closed".into());
    }

    /// Puts an issue in a milestone, or takes it out of the one it is in.
    pub(crate) fn place_issue(&self, number: i64, milestone: Option<i64>) {
        self.held_issues()
            .change(number, |issue| issue.milestone = milestone);
    }

    /// Opens a closed issue again.
    pub(crate) fn reopen_issue(&self, number: i64) {
        let mut held = self.held_issues();
        held.closed_as.remove(&number);
        held.change(number, |issue| issue.state = "open".into());
    }

    /// Deletes an issue: no read lists it and a change of it is a 404.
    pub(crate) fn delete_issue(&self, number: i64) {
        let deleted = self.held_issues().issues.remove(&number);
        deleted.expect("no such issue");
    }

    /// Comments on an issue, which changes the issue too. Answers the
    /// comment's id.
    pub(crate) fn comment_on_issue(&self, number: i64, body: &str, author: &str) -> String {
        let mut held = self.held_issues();
        let now = held.change(number, |_| {});
        held.say(number, body, author, now)
    }

    /// The comments the hub holds on an issue, oldest first.
    pub(crate) fn issue_comments(&self, number: i64) -> Vec<HubIssueComment> {
        let mut comments = self.held_issues().comments.clone();
        comments.retain(|comment| comment.issue_number == number);
        comments
    }

    /// Gives a comment a new text, which changes its issue too.
    pub(crate) fn edit_issue_comment(&self, id: &str, body: &str) {
        let mut held = self.held_issues();
        let at = held
            .comments
            .iter()
            .position(|comment| comment.id == id)
            .expect("no such comment");
        let number = held.comments[at].issue_number;
        let now = held.change(number, |_| {});
        let comment = &mut held.comments[at];
        comment.body = body.into();
        comment.updated_at = Some(now);
    }

    /// A comment on a pull request, which a hub lists beside those on issues.
    /// It changes no issue. Answers the comment's id.
    pub(crate) fn comment_on_pull(&self, number: i64, body: &str, author: &str) -> String {
        let mut held = self.held_issues();
        let now = held.stamp();
        held.say(number, body, author, now)
    }

    /// Refuses every read of issues, comments and milestones with `status`,
    /// until `None`.
    pub(crate) fn refuse_issues(&self, status: Option<u16>) {
        self.held_issues().refusal = status.map(|status| HubError {
            status: Some(status),
            message: format!("Memory refused the issues ({status}): Forbidden"),
            rate_limited_until: None,
        });
    }

    /// Refuses every read of issues, comments and milestones for a rate limit
    /// that lifts at `until`.
    pub(crate) fn limit_issues(&self, until: DateTime<Utc>) {
        self.held_issues().refusal = Some(HubError {
            status: Some(403),
            message: "Memory refused the issues (403): rate limit exceeded".into(),
            rate_limited_until: Some(until),
        });
    }

    /// From now on the hub is one that has no issues to read.
    pub(crate) fn hide_issues(&self) {
        self.held_issues().hidden = true;
    }

    pub(super) fn has_issues(&self) -> bool {
        !self.held_issues().hidden
    }

    /// Logs a read, and fails it while reads are refused.
    pub(super) fn asked(&self, method: &'static str) -> Result<()> {
        self.log(method);
        match self.held_issues().refusal.clone() {
            Some(refused) => Err(Error::new(refused)),
            None => Ok(()),
        }
    }

    /// A moment later than every change so far and earlier than every change
    /// after it.
    pub(crate) fn moment(&self) -> String {
        self.held_issues().stamp()
    }

    pub(super) fn held_issues(&self) -> MutexGuard<'_, Issues> {
        self.1.lock().unwrap()
    }
}

#[async_trait]
impl HubIssues for MemoryHub {
    async fn issues_since(&self, _: &str, _: &str, since: Option<&str>) -> Result<Vec<HubIssue>> {
        self.asked("issues_since")?;
        let since = parsed("issues_since", since)?;
        let issues = self.held_issues().issues.values().cloned().collect();
        Ok(changed(issues, since, |issue| issue.updated_at.as_deref()))
    }

    async fn issue_comments_since(
        &self,
        _: &str,
        _: &str,
        since: Option<&str>,
    ) -> Result<Vec<HubIssueComment>> {
        self.asked("issue_comments_since")?;
        let since = parsed("issue_comments_since", since)?;
        let comments = self.held_issues().comments.clone();
        Ok(changed(comments, since, |comment| {
            comment.updated_at.as_deref()
        }))
    }

    async fn create_issue(&self, _: &str, _: &str, issue: &NewIssue<'_>) -> Result<HubIssue> {
        MemoryHub::create_issue(self, issue)
    }

    async fn change_issue(
        &self,
        _: &str,
        _: &str,
        number: i64,
        change: &IssueChange<'_>,
    ) -> Result<HubIssue> {
        MemoryHub::change_issue(self, number, change)
    }

    async fn comment_on_issue(
        &self,
        _: &str,
        _: &str,
        number: i64,
        body: &str,
    ) -> Result<HubIssueComment> {
        self.write_comment(number, body)
    }

    async fn milestones(&self, _: &str, _: &str) -> Result<Vec<HubMilestone>> {
        MemoryHub::milestones(self)
    }

    async fn create_milestone(&self, _: &str, _: &str, title: &str) -> Result<HubMilestone> {
        MemoryHub::create_milestone(self, title)
    }

    async fn rename_milestone(
        &self,
        _: &str,
        _: &str,
        number: i64,
        title: &str,
    ) -> Result<HubMilestone> {
        MemoryHub::rename_milestone(self, number, title)
    }
}

pub(super) fn user(login: &str) -> HubUser {
    HubUser {
        login: login.into(),
        avatar_url: None,
        bot: login == BOT,
    }
}

/// The moment a caller asks from. One that does not read is refused.
fn parsed(method: &str, since: Option<&str>) -> Result<Option<DateTime<FixedOffset>>> {
    since
        .map(DateTime::parse_from_rfc3339)
        .transpose()
        .map_err(|_| refusal(method, 422, "since is not a time"))
}

/// The entries changed at or after `since`, least recently changed first.
fn changed<T>(
    mut entries: Vec<T>,
    since: Option<DateTime<FixedOffset>>,
    updated_at: impl Fn(&T) -> Option<&str>,
) -> Vec<T> {
    let moment = |entry: &T| updated_at(entry).and_then(|at| DateTime::parse_from_rfc3339(at).ok());
    // `None` is before every moment, so without a `since` everything is kept.
    entries.retain(|entry| moment(entry) >= since);
    entries.sort_by_key(moment);
    entries
}
