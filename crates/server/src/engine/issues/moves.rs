//! Moving a task to a status the workflow names, starting the agent that
//! owns it, and deciding which agent takes the next turn.

use crate::engine::*;
use crate::finish::Merged;
use crate::model::Issue;
use crate::outside::leaves_the_line;
use crate::services::hub_issues::HubIssueService;
use crate::services::reviews::Judgement;
use crate::services::{AgentService, IssueService, ReviewService, RunService};
use crate::waits::Asked;
use hulahoop_core::workflow::Owner;

impl Engine {
    /// A move a person makes, held to the document: only a status the current one
    /// declares is a move, so a stopped task has the exits its workflow names and
    /// nothing else. The person, when given, is recorded on the move.
    pub async fn move_declared_as(
        &self,
        issue_id: Uuid,
        target: IssueStatus,
        actor: Option<Uuid>,
    ) -> Result<Issue> {
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        // Before the document is asked: it has no section for Cancelled, and
        // its refusal would not say that a person has to accept the task.
        if leaves_the_line(target) {
            self.refuse_unaccepted(&issue).await?;
        }
        if self.moves_as_parent(&issue).await? {
            return Ok(self.move_parent_as(&issue, target, actor).await?.parent);
        }
        if target == IssueStatus::Done {
            return self.move_to_done_as(&issue, actor).await;
        }
        let moves = self
            .workflow_moves(issue.workspace_id, issue.status_enum())
            .await?;
        if !moves.contains(&target) {
            bail!(Self::undeclared(&issue, target, &moves));
        }
        self.move_to_as(issue_id, target, actor, None).await
    }

    /// The refusal of a move the workflow document does not declare.
    pub(crate) fn undeclared(issue: &Issue, target: IssueStatus, moves: &[IssueStatus]) -> String {
        let allowed = match moves {
            [] => "nothing".to_string(),
            moves => moves
                .iter()
                .map(|status| status.title())
                .collect::<Vec<_>>()
                .join(", "),
        };
        format!(
            "the document does not move `{}` to {}. It names {}.",
            issue.status_enum().title(),
            target.title(),
            allowed
        )
    }

    /// Move a task to a status by name.
    ///
    /// The state machine only knows the shapes it was born with; a workflow is
    /// what decides where a task goes next. Everything a transition does besides
    /// the shape — clearing a block, dispatching whoever owns the new status —
    /// happens here too, because the workflow is the source of truth.
    pub async fn move_to(&self, issue_id: Uuid, target: IssueStatus) -> Result<Issue> {
        self.move_to_as(issue_id, target, None, None).await
    }

    /// [`Self::move_to`] on behalf of `actor`. With `merged`, the move is to
    /// Done and the merge is recorded in the same write as the status.
    pub(crate) async fn move_to_as(
        &self,
        issue_id: Uuid,
        target: IssueStatus,
        actor: Option<Uuid>,
        merged: Option<&Merged>,
    ) -> Result<Issue> {
        let issue_before = IssueService::new(&self.db).get(issue_id).await?;
        if issue_before.status_enum() == target {
            return Ok(issue_before);
        }
        if leaves_the_line(target) {
            self.refuse_unaccepted(&issue_before).await?;
        }
        // A task that goes to Blocked remembers where it was, whoever moved it:
        // answering the block is what sends it back there.
        let status_before = (target == IssueStatus::Blocked)
            .then(|| issue_before.status_enum().as_str().to_string());
        if !self
            .write_status(issue_id, target, status_before, merged)
            .await?
        {
            return IssueService::new(&self.db).get(issue_id).await;
        }

        // A blocked task remembers whose turn it was, so an answer can pick up
        // there; any other move starts the status from the top.
        if target != IssueStatus::Blocked {
            let _ = self.reset_turns(issue_id, target).await;
        }
        self.record_status_event(issue_id, issue_before.status_enum(), target, actor)
            .await?;
        self.wake_issue_sync_when_finished(issue_id, target).await;
        // Back where its repository was chosen, before anything was written
        // there, a task chooses again.
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        if let Err(error) = self.reopen_repository_choice(&issue, target).await {
            tracing::warn!(issue = %issue_id, %error, "could not give the repository choice back");
        }
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        self.retire_checkout_when_finished(&issue, issue_before.status_enum())
            .await;
        self.after_finish(&issue, issue_before.status_enum()).await;
        self.follow_family(issue_id).await;
        // In review is where a person reads the work, and they read it on the
        // pull request, whoever made the move: an agent's handover or a person.
        // A parent has no pull request: its sub-tasks have one each.
        if target == IssueStatus::InReview && !self.is_parent(issue_id).await? {
            if let Err(error) = self.ensure_pull_request(&issue).await {
                let _ = self
                    .comment(
                        issue_id,
                        hulahoop_core::AuthorType::Server,
                        None,
                        &format!("the pull request could not be opened: {error}"),
                        false,
                    )
                    .await;
            }
        }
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

    /// A finished task's hub issue is closed by the issue poll; this has it run
    /// now. Without the wake the next round closes it, so a failure is logged.
    async fn wake_issue_sync_when_finished(&self, issue_id: Uuid, target: IssueStatus) {
        if !matches!(target, IssueStatus::Done | IssueStatus::Cancelled) {
            return;
        }
        match HubIssueService::new(&self.db).of_issue(issue_id).await {
            Ok(Some(_)) => self.issue_sync.wake.notify_one(),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(issue = %issue_id, %error, "could not wake the issue sync");
            }
        }
    }

    /// What a run on this status *is*, for the record: a review, or work.
    ///
    /// It no longer decides who may run — the workflow names the agent. It only
    /// tells the engine which shape of completion to expect, because a review
    /// writes a verdict and work opens a pull request.
    /// Start a run when the workflow says an agent owns this status, and only
    /// while the task can still move: a blocked task waits for a person, and a
    /// finished one is done. A section that names an agent in either place would
    /// otherwise start turns on a task nobody can advance.
    pub(crate) async fn dispatch_if_agent_owns(&self, issue: &Issue) -> Result<()> {
        let status = issue.status_enum();
        if status == IssueStatus::Blocked || status.is_terminal() {
            return Ok(());
        }
        if issue.onboards_repo_id.is_some() {
            return self.dispatch_onboarding(issue).await;
        }
        if self.is_parent(issue.id).await? {
            return Ok(());
        }
        if let Some(other) = self.held_by(issue).await? {
            tracing::info!(issue = %issue.issue_key, waits_for = %other, "held: not started");
            return Ok(());
        }
        if HubIssueService::new(&self.db)
            .awaiting(issue.id)
            .await?
            .is_some()
        {
            tracing::info!(issue = %issue.issue_key, "from outside, not accepted: not started");
            return Ok(());
        }
        let workspace = issue.workspace_id;
        if self.workflow_owner(workspace, issue.status_enum()).await? != Owner::Agent {
            return Ok(());
        }
        // One live run per issue, and no second reviewer pass for a head that
        // already has a verdict.
        let live = RunService::new(&self.db).live_on(issue.id).await?;
        if live.is_some() {
            return Ok(());
        }
        // Who serves the turn is the workflow's decision, and only that: what the
        // turn turns out to be is read from what it does, not from who did it.
        let named = self.next_turn_agent(issue).await?;
        let agent = self.agent_for_name(workspace, named.as_deref()).await?;
        // A head that already carries a verdict is not judged twice: the agent
        // who judged it has nothing to add until the work changes. Anyone else
        // still takes the turn, so a rework asked for after an approval (a
        // person's "request changes") reaches the agent who does the work.
        // With nobody named, there is no telling who would judge, so any verdict
        // on the head holds the turn as before.
        if let Some(head) = issue.current_run_id {
            let reviewed = ReviewService::new(&self.db).judged(head, agent).await?;
            if reviewed {
                return Ok(());
            }
        }
        // A status that keeps passing the turn around gets fenced: the cap is in
        // the document (`Turns:`), and hitting it is a question for a person.
        let cap = self.turn_cap(workspace, issue.status_enum()).await?;
        if issue.turns_used >= cap {
            let _ = self
                .comment(
                    issue.id,
                    hulahoop_core::AuthorType::Server,
                    None,
                    &format!(
                        "`{}` has taken {used} turns, which is the limit this workflow sets (`Turns: {cap}`). Somebody has to look at it.",
                        issue.status_enum().title(),
                        used = issue.turns_used
                    ),
                    // Pinned, so the blocked task shows why it stopped instead
                    // of waiting on a question nobody asked.
                    true,
                )
                .await;
            self.move_to(issue.id, IssueStatus::Blocked).await?;
            return Ok(());
        }
        self.notice_rounds(issue, cap).await?;
        // A queue where everybody has served is the workflow's answer, so an
        // automatic turn stays quiet instead of handing the work to whoever
        // happens to be bound to the project.
        let queued: Vec<String> = serde_json::from_str(&issue.turn_queue).unwrap_or_default();
        if !queued.is_empty() && agent.is_none() {
            return Ok(());
        }

        // The parent is the turn this one answers: that is where the message
        // the next agent has to read lives.
        let parent = self.turn_to_answer(issue, agent).await?;
        // The turn is spent with the run that takes it, in one write: a start
        // the server refused (no preflight yet, the run cap) costs the task
        // nothing, and a run that fails at once refunds a turn already spent.
        self.start_run_spending(issue.id, agent, parent, true, Asked::Server, None)
            .await?;
        Ok(())
    }

    pub(crate) async fn next_turn_agent(&self, issue: &Issue) -> Result<Option<String>> {
        let queue: Vec<String> = serde_json::from_str(&issue.turn_queue).unwrap_or_default();
        let served: Vec<String> = serde_json::from_str(&issue.turn_served).unwrap_or_default();
        if queue.is_empty() {
            // A task that predates the queue still gets one turn from the document.
            if served.is_empty() {
                return self
                    .workflow_agent(issue.workspace_id, issue.status_enum())
                    .await;
            }
            return Ok(None);
        }
        for name in queue {
            let id = self
                .agent_for_name(issue.workspace_id, Some(&name))
                .await?
                .map(|id| id.to_string());
            match id {
                Some(id) if served.contains(&id) => continue,
                Some(_) => return Ok(Some(name)),
                // A name nobody answers to cannot take a turn.
                None => continue,
            }
        }
        Ok(None)
    }

    /// The run whose message the next turn has to read.
    ///
    /// While the newest review of the task's head asks for changes, that review
    /// is it, whatever happened since: a rework that was cut short, or a turn
    /// that changed nothing and left the task for a person, did not answer it.
    /// The reviewer's own next turn is the exception, since it wrote it.
    /// Otherwise it is the last turn that was finished, whoever took it.
    async fn turn_to_answer(&self, issue: &Issue, agent: Option<Uuid>) -> Result<Option<Uuid>> {
        if let Some(head) = issue.current_run_id {
            let newest = ReviewService::new(&self.db).newest_judgement(head).await?;
            if let Some(Judgement {
                verdict,
                reviewer_run_id: Some(review),
                reviewer_agent_id: reviewer,
            }) = newest
            {
                if verdict == "changes_requested" && reviewer != agent {
                    return Ok(Some(review));
                }
            }
        }
        self.last_handover_run(issue.id).await
    }

    /// The newest run on this task that finished its turn and so handed
    /// something over: a message, a review, a head.
    ///
    /// A run that failed, timed out or was cancelled is passed over. It was cut
    /// short, by the host or by a person, and has nothing for the next agent to
    /// read; the turn it was answering is still the one to answer.
    pub async fn last_handover_run(&self, issue_id: Uuid) -> Result<Option<Uuid>> {
        RunService::new(&self.db)
            .newest_succeeded(issue_id, false, None)
            .await
    }

    /// Resolve the workflow's `Agent:` value to a concrete agent: a name in the
    /// workspace wins, `any` and an empty value fall back to the project binding.
    pub(crate) async fn agent_for_name(
        &self,
        workspace_id: Uuid,
        name: Option<&str>,
    ) -> Result<Option<Uuid>> {
        if let Some(name) = name.map(|name| name.trim().trim_start_matches('@')) {
            if !name.eq_ignore_ascii_case("any") {
                // `@TestAuthor`, `test author` and `TestAuthor` are the same
                // person; spaces and the `@` are how people write, not identity.
                let found = AgentService::new(&self.db)
                    .find_by_name(workspace_id, name)
                    .await?;
                if let Some(id) = found {
                    return Ok(Some(id));
                }
            }
        }
        Ok(None)
    }
}
