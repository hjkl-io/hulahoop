//! Tasks from outside: an issue anyone on the internet may have filed, which
//! nothing but a person may start or move on until a person accepts it.
//!
//! The engine refuses where work starts and does not know who asked. The
//! edges where a person acts record the acceptance first, so an edge that
//! forgets to refuses a person and never lets an agent through.

use crate::db::now_rfc3339;
use crate::engine::Engine;
use crate::model::Issue;
use crate::services::hub_issues::HubIssueService;
use crate::services::personal_tokens::PersonalTokenService;
use crate::services::IssueLinkService;
use anyhow::{bail, Result};
use hulahoop_core::IssueStatus;
use uuid::Uuid;

/// Whether a status is one an unaccepted task may not be in.
pub(crate) fn leaves_the_line(target: IssueStatus) -> bool {
    !matches!(target, IssueStatus::Backlog | IssueStatus::Cancelled)
}

impl Engine {
    /// Records that a person accepted the task, and its sub-tasks in Backlog
    /// when it is a parent. The parent then takes the status its sub-tasks
    /// earned while it waited. Nothing to do on any other task.
    pub async fn accept_outside(&self, issue_id: Uuid, by: Uuid) -> Result<()> {
        let links = HubIssueService::new(&self.db);
        let now = now_rfc3339();
        let accepted = links.accept(issue_id, by, &now).await?;
        let subs = IssueLinkService::new(&self.db)
            .sub_task_standings(issue_id)
            .await?;
        for sub in subs {
            if sub.status == IssueStatus::Backlog.as_str() {
                links.accept(sub.id, by, &now).await?;
            }
        }
        if accepted {
            self.follow_sub_tasks(issue_id).await?;
        }
        Ok(())
    }

    /// Fails with the reason while the task came from outside and no person
    /// has accepted it.
    pub(crate) async fn refuse_unaccepted(&self, issue: &Issue) -> Result<()> {
        let Some(link) = HubIssueService::new(&self.db).awaiting(issue.id).await? else {
            return Ok(());
        };
        bail!(
            "`{key}` came from GitHub issue #{n}, filed by @{login}, who is not in this workspace. A person has to start it, move it out of Backlog or give it a milestone first.",
            key = issue.issue_key,
            n = link.number,
            login = link.author_login,
        )
    }

    /// Whether `login` on `hub` belongs to nobody in the workspace.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the poll that files hub issues is its caller")
    )]
    pub(crate) async fn outsider(
        &self,
        workspace_id: Uuid,
        hub: &str,
        login: &str,
    ) -> Result<bool> {
        let member = PersonalTokenService::new(&self.db)
            .login_of_member(workspace_id, hub, login)
            .await?;
        Ok(!member)
    }
}

#[cfg(test)]
pub(crate) mod tests;
