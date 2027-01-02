//! Why a task is not an issue on its hub, for the task panel and `read_task`.

use super::IssueSync;
use crate::engine::Engine;
use crate::model::Issue;
use crate::services::issues::CLOSED;
use crate::services::{HubIssueService, RepoService};
use anyhow::Result;

/// Why a task is not an issue on its hub, as a word the app and Lumi read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    /// Only a task in a milestone is published.
    NoMilestone,
    /// Nothing is missing; the poll has not sent it yet.
    NextSync,
    /// Its repository, or its project, only takes issues in.
    InboundOnly,
    /// It waits for a repository to be chosen.
    NoRepository,
}

impl Hint {
    /// The word it is shown as.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoMilestone => "no_milestone",
            Self::NextSync => "next_sync",
            Self::InboundOnly => "inbound_only",
            Self::NoRepository => "no_repository",
        }
    }
}

impl Engine {
    /// Why the task is not an issue on its hub. `None` for a task that has a
    /// link, and when there is nothing to say.
    pub async fn hub_issue_hint(&self, issue: &Issue) -> Result<Option<Hint>> {
        let link = HubIssueService::new(&self.db).of_issue(issue.id).await?;
        if link.is_some() {
            return Ok(None);
        }
        let repos = RepoService::new(&self.db);
        if let Some(repo) = issue.repo_id {
            let mode = repos.issue_sync(repo).await?;
            return Ok(hint(mode, issue, Hint::NextSync));
        }
        let Some(project) = issue.project_id else {
            return Ok(None);
        };
        let mode = strongest(&repos.issue_syncs_in(project).await?);
        Ok(hint(mode, issue, Hint::NoRepository))
    }
}

/// The mode that speaks for a project: Two-way over Inbound over Off.
fn strongest(modes: &[IssueSync]) -> IssueSync {
    [IssueSync::TwoWay, IssueSync::Inbound]
        .into_iter()
        .find(|mode| modes.contains(mode))
        .unwrap_or(IssueSync::Off)
}

/// What `mode` has to say of a task with no link; `waiting` is what an open
/// task in a milestone waits for on Two-way.
fn hint(mode: IssueSync, issue: &Issue, waiting: Hint) -> Option<Hint> {
    let finished = CLOSED.contains(&issue.status.as_str()) || issue.merged_at.is_some();
    match mode {
        IssueSync::Off => None,
        IssueSync::Inbound => Some(Hint::InboundOnly),
        IssueSync::TwoWay if issue.milestone_id.is_none() => Some(Hint::NoMilestone),
        IssueSync::TwoWay if finished => None,
        IssueSync::TwoWay => Some(waiting),
    }
}
