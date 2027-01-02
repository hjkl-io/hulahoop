//! Tasks into hub issues: a task in a milestone becomes one issue, and the
//! issue's title, text and milestone follow the task's. It compares what the
//! hub was last sent with what the tasks say now, so an edit itself sends
//! nothing.

use super::import::text_hash;
use super::poll::Round;
use crate::engine::Engine;
use crate::hub::{HubError, HubIssue, IssueChange, NewIssue};
use crate::model::Issue;
use crate::services::hub_issues::{HubIssueLink, NewLink, BY_HULAHOOP};
use crate::services::{HubIssueService, IssueService};
use anyhow::{Context, Error, Result};
use body::sent_body;
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

pub(super) mod body;

/// Most new issues one repository gets in a round.
const NEW_PER_ROUND: u64 = 30;

/// The text a task's issue is to hold, and the hash that tells whether it does.
struct Text {
    body: String,
    hash: String,
}

impl Text {
    fn of(task: &Issue) -> Self {
        let body = sent_body(&task.body, &task.issue_key, task.id);
        let hash = text_hash(&task.title, &body);
        Self { body, hash }
    }
}

/// The first failure of a pass that goes on when the hub refuses one task.
#[derive(Default)]
pub(super) struct Failures {
    first: Option<Error>,
}

impl Failures {
    /// Takes the outcome of one task. Fails when the next one would meet the
    /// same: with a rate limit itself, so the round ends on it, and otherwise
    /// with the first failure of the pass.
    pub(super) fn take(&mut self, outcome: Result<()>) -> Result<()> {
        let Err(error) = outcome else {
            return Ok(());
        };
        if HubError::rate_limit(&error).is_some() {
            return Err(error);
        }
        let status = HubError::of(&error).and_then(|refused| refused.status);
        let ends = status.is_none() || HubError::is_denied(&error);
        let first = self.first.take().unwrap_or(error);
        if ends {
            return Err(first);
        }
        self.first = Some(first);
        Ok(())
    }

    /// Keeps a failure that concerns one thing only, whatever its status, so
    /// the pass goes on.
    pub(super) fn note(&mut self, error: Error) {
        self.first.get_or_insert(error);
    }

    fn outcome(self) -> Result<()> {
        self.first.map_or(Ok(()), Err)
    }
}

/// The link of a task to the issue Hulahoop's own login wrote for it, in the
/// hub milestone `milestone`.
pub(super) fn own_link<'a>(
    round: &'a Round<'_>,
    issue_id: Uuid,
    issue: &'a HubIssue,
    text_seen: &'a str,
    milestone: Option<i64>,
) -> NewLink<'a> {
    NewLink {
        issue_id,
        repo_id: round.repo.id,
        number: issue.number,
        url: &issue.url,
        created_by: BY_HULAHOOP,
        author_login: round.bot_login.as_deref().unwrap_or_default(),
        outside: false,
        state: &issue.state,
        text_seen,
        hub_updated_at: issue.updated_at.as_deref(),
        milestone_number: milestone,
    }
}

impl Engine {
    /// Sends what the hub lacks: the milestones, then new issues, then the
    /// text and the milestone of those whose task changed. Answers `false`, and
    /// sends nothing, when the login may not write issues.
    pub(super) async fn publish_issues(&self, round: &Round<'_>) -> Result<bool> {
        let allowed = round.login.may_write_issues(round.owner, round.name);
        if !allowed.await? {
            return Ok(false);
        }
        let mut failures = Failures::default();
        let waiting = IssueService::new(&self.db)
            .unpublished_in(round.repo.id, NEW_PER_ROUND)
            .await?;
        let links = HubIssueService::new(&self.db)
            .in_repo(round.repo.id)
            .await?;
        let ids: Vec<Uuid> = links.iter().map(|link| link.issue_id).collect();
        let tasks = IssueService::new(&self.db).by_ids(&ids).await?;
        let tasks: HashMap<Uuid, Issue> = tasks.into_iter().map(|task| (task.id, task)).collect();
        let wanted: BTreeSet<Uuid> = waiting
            .iter()
            .chain(tasks.values())
            .filter_map(|task| task.milestone_id)
            .collect();
        let numbers = self.send_milestones(round, &wanted, &mut failures).await?;

        for task in &waiting {
            // Without its milestone it waits, rather than show outside it.
            if let Some(number) = numbers.of(task) {
                failures.take(self.publish_issue(round, task, number).await)?;
            }
        }
        for link in links.iter().filter(|link| link.created_by == BY_HULAHOOP) {
            if let Some(task) = tasks.get(&link.issue_id) {
                failures.take(self.send_text(round, link, task).await)?;
            }
        }
        self.attach_issues(round, &links, &tasks, &numbers, &mut failures)
            .await?;
        failures.outcome()?;
        Ok(true)
    }

    /// Files a task as an issue in its hub milestone and links the two.
    async fn publish_issue(&self, round: &Round<'_>, task: &Issue, milestone: i64) -> Result<()> {
        let text = Text::of(task);
        let new = NewIssue {
            title: &task.title,
            body: &text.body,
            milestone: Some(milestone),
        };
        let issue = round
            .hub
            .create_issue(round.owner, round.name, &new)
            .await
            .with_context(|| format!("`{}` was not published", task.issue_key))?;
        let link = own_link(round, task.id, &issue, &text.hash, Some(milestone));
        HubIssueService::link_in(&self.db.orm, link).await
    }

    /// Writes the issue again when its task's text is not what was last sent.
    async fn send_text(&self, round: &Round<'_>, link: &HubIssueLink, task: &Issue) -> Result<()> {
        let text = Text::of(task);
        if text.hash == link.text_seen {
            return Ok(());
        }
        let change = IssueChange {
            title: Some(&task.title),
            body: Some(&text.body),
            milestone: None,
            close: None,
        };
        let number = link.number;
        let issue = round
            .hub
            .change_issue(round.owner, round.name, number, &change)
            .await
            .with_context(|| format!("`{}`'s issue #{number} was not updated", task.issue_key))?;
        // Closed or reopened since the last read: without the new time the
        // next read still follows it and writes its note.
        let updated_at = issue.updated_at.filter(|_| issue.state == link.state);
        HubIssueService::new(&self.db)
            .set_sent(link.issue_id, &text.hash, updated_at.as_deref())
            .await
    }
}

#[cfg(test)]
mod tests;
