//! Hub issues into tasks: filing a new one, and following the text and the
//! state of one that came in before. An issue Hulahoop wrote itself is never
//! filed: it is linked to the task its marker names.

use super::poll::{parsed, Round};
use super::publish::body::marked_task;
use super::publish::own_link;
use crate::db::sha256_hex;
use crate::engine::{priority, Engine};
use crate::hub::HubIssue;
use crate::services::hub_issues::{HubIssueLink, NewLink, BY_HUB, BY_HULAHOOP};
use crate::services::issues::{IssueRecord, TextField};
use crate::services::{HubIssueService, IssueService};
use anyhow::Result;
use hulahoop_core::AuthorType;
use sea_orm::TransactionTrait;
use uuid::Uuid;

/// The state of an issue nobody works on any more.
const CLOSED: &str = "closed";

/// What a link remembers of an issue's text, to tell a change on the hub from
/// a tick written into the task here.
pub(crate) fn text_hash(title: &str, body: &str) -> String {
    sha256_hex(format!("{title}\n{body}").as_bytes())
}

impl Engine {
    /// Brings in what changed since the last round. Answers how far it came,
    /// as the hub's own time of the last issue handled, and the failure that
    /// stopped it there.
    pub(super) async fn import_issues(&self, round: &Round<'_>) -> (Option<String>, Result<()>) {
        let sync = round.sync;
        let since = sync.issues_seen_until.as_ref().unwrap_or(&sync.started_at);
        let listed = round
            .hub
            .issues_since(round.owner, round.name, Some(since))
            .await;
        let issues = match listed {
            Ok(issues) => issues,
            Err(error) => return (None, Err(error)),
        };
        let mut seen = None;
        for issue in issues {
            // Without a time it changed there is no cursor to carry on from.
            if parsed(issue.updated_at.as_deref()).is_none() {
                continue;
            }
            if let Err(error) = self.import_issue(round, &issue).await {
                return (seen, Err(error));
            }
            seen = issue.updated_at;
        }
        (seen, Ok(()))
    }

    async fn import_issue(&self, round: &Round<'_>, issue: &HubIssue) -> Result<()> {
        let link = HubIssueService::new(&self.db)
            .by_number(round.repo.id, issue.number)
            .await?;
        if let Some(link) = link {
            return self.follow_issue(&link, issue).await;
        }
        if round.bot_login.as_ref() == Some(&issue.author.login) {
            return self.adopt_issue(round, issue).await;
        }
        let created = parsed(issue.created_at.as_deref());
        if created.is_some() && created >= parsed(Some(&round.sync.started_at)) {
            self.file_issue(round, issue).await?;
        }
        Ok(())
    }

    /// Links an issue Hulahoop wrote to its task, when a crash kept the link
    /// from being stored. Nothing happens when its marker names no task of this
    /// repository, or one that has its issue.
    async fn adopt_issue(&self, round: &Round<'_>, issue: &HubIssue) -> Result<()> {
        let body = issue.body.as_deref().unwrap_or_default();
        let Some(task_id) = marked_task(body) else {
            return Ok(());
        };
        let task = IssueService::new(&self.db).find(task_id).await?;
        if task.and_then(|task| task.repo_id) != Some(round.repo.id) {
            return Ok(());
        }
        let links = HubIssueService::new(&self.db);
        if links.of_issue(task_id).await?.is_some() {
            return Ok(());
        }
        // What the hub holds, so that an edit made since is still sent.
        let hash = text_hash(&issue.title, body);
        let link = own_link(round, task_id, issue, &hash, issue.milestone);
        HubIssueService::link_in(&self.db.orm, link).await
    }

    /// Takes over what changed on the hub. The task's status is never moved,
    /// and the text of a task Hulahoop published is its own.
    async fn follow_issue(&self, link: &HubIssueLink, issue: &HubIssue) -> Result<()> {
        // Every round reads the last issue again, and must write nothing then.
        if link.hub_updated_at == issue.updated_at {
            return Ok(());
        }
        let body = issue.body.as_deref().unwrap_or_default();
        let ours = link.created_by == BY_HULAHOOP;
        let hash = if ours {
            link.text_seen.clone()
        } else {
            text_hash(&issue.title, body)
        };
        if hash != link.text_seen {
            let tasks = IssueService::new(&self.db);
            tasks
                .set_text(link.issue_id, TextField::Title, &issue.title)
                .await?;
            tasks.set_text(link.issue_id, TextField::Body, body).await?;
        }
        if issue.state != link.state {
            self.state_note(link.issue_id, issue).await?;
        }
        HubIssueService::new(&self.db)
            .set_seen(
                link.issue_id,
                &issue.state,
                &hash,
                issue.updated_at.as_deref(),
            )
            .await
    }

    /// Files an issue as a Backlog task, together with its link.
    async fn file_issue(&self, round: &Round<'_>, issue: &HubIssue) -> Result<()> {
        let repo = round.repo;
        let login = issue.author.login.as_str();
        let outside = self.outsider(round.workspace, &repo.hub, login).await?;
        let (number, issue_key) = self
            .next_issue_key(round.workspace, Some(repo.project_id))
            .await?;
        let body = issue.body.as_deref().unwrap_or_default();
        let record = IssueRecord {
            workspace_id: round.workspace,
            project_id: Some(repo.project_id),
            repo_id: Some(repo.id),
            milestone_id: None,
            number,
            issue_key: &issue_key,
            title: &issue.title,
            body,
            priority: priority(None)?,
            due_date: None,
        };

        let tx = self.db.orm.begin().await?;
        let issue_id = IssueService::create_in(&tx, record).await?;
        let link = NewLink {
            issue_id,
            repo_id: repo.id,
            number: issue.number,
            url: &issue.url,
            created_by: BY_HUB,
            author_login: login,
            outside,
            state: &issue.state,
            text_seen: &text_hash(&issue.title, body),
            hub_updated_at: issue.updated_at.as_deref(),
            // One somebody chose on the hub is not Hulahoop's to take off.
            milestone_number: None,
        };
        HubIssueService::link_in(&tx, link).await?;
        tx.commit().await?;

        if issue.state == CLOSED {
            self.state_note(issue_id, issue).await?;
        }
        Ok(())
    }

    /// Notes on the task that its issue was closed or reopened.
    async fn state_note(&self, issue_id: Uuid, issue: &HubIssue) -> Result<()> {
        let change = if issue.state == CLOSED {
            "closed"
        } else {
            "reopened"
        };
        let note = format!("Issue #{} was {change} on GitHub.", issue.number);
        self.comment(issue_id, AuthorType::Server, None, &note, false)
            .await?;
        Ok(())
    }
}
