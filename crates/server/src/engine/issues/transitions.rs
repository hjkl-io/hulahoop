//! A task's status transitions: the state machine's move and its record.

use crate::engine::*;
use crate::model::Issue;
use crate::outside::leaves_the_line;
use crate::services::IssueService;

impl Engine {
    pub async fn transition(&self, issue_id: Uuid, event: IssueEvent) -> Result<Issue> {
        self.transition_as(issue_id, event, None).await
    }

    /// [`Self::transition`] on behalf of a person, who is recorded on the move.
    pub async fn transition_as(
        &self,
        issue_id: Uuid,
        event: IssueEvent,
        actor: Option<Uuid>,
    ) -> Result<Issue> {
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        let from = issue.status_enum();
        let to = hulahoop_core::next(from, &event).map_err(|error| anyhow!(error))?;
        if to != from && leaves_the_line(to) {
            self.refuse_unaccepted(&issue).await?;
        }
        let now = Utc::now().to_rfc3339();

        let status_before = if to == IssueStatus::Blocked {
            Some(from.as_str().to_string())
        } else if from == IssueStatus::Blocked && to != IssueStatus::Blocked {
            None
        } else {
            issue.status_before_blocked.clone()
        };

        IssueService::new(&self.db)
            .set_status(issue_id, to.as_str(), status_before, &now)
            .await?;

        // A new status means a new round of turns; staying put (`Start`, a
        // self-move) keeps the queue, so the cap counts real turns instead of
        // being reset by every attempt. A blocked task remembers whose turn it
        // was, so an answer can pick up there.
        if from != to {
            if to != IssueStatus::Blocked {
                let _ = self.reset_turns(issue_id, to).await;
            }
            self.record_status_event(issue_id, from, to, actor).await?;
        }
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        self.retire_checkout_when_finished(&issue, from).await;
        self.after_finish(&issue, from).await;
        self.follow_family(issue_id).await;
        // A run that failed or was cancelled leaves the task where it is, for a
        // person to decide: starting the next attempt here retried at once, and a
        // broken host (a full disk) burned a run every second.
        if matches!(event, IssueEvent::CancelRun) && from == to {
            return Ok(issue);
        }
        // Moving a task into a status an agent owns is the dispatch: nobody has
        // to press start, and nothing starts twice because the run table allows
        // one live run per issue.
        if let Err(error) = Box::pin(self.dispatch_if_agent_owns(&issue)).await {
            let _ = self
                .comment(
                    issue_id,
                    hulahoop_core::AuthorType::Server,
                    None,
                    &format!("the workflow wants an agent here, but none could start: {error}"),
                    false,
                )
                .await;
        }
        IssueService::new(&self.db).get(issue_id).await
    }

    /// Who moved a task where: the history a person reads, with the actor's name.
    /// A move the server makes itself has no actor.
    pub(super) async fn record_status_event(
        &self,
        issue_id: Uuid,
        from: IssueStatus,
        to: IssueStatus,
        actor: Option<Uuid>,
    ) -> Result<()> {
        IssueService::new(&self.db)
            .record_status_change(issue_id, from.as_str(), to.as_str(), actor)
            .await
    }
}
