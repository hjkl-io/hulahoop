//! Turns a task is owed: the notice when a status keeps passing between two
//! agents, the retry after a probe, a run the server could not finish, the
//! refund and the probe itself.

use crate::engine::*;
use crate::model::Issue;
use crate::services::{
    AgentService, CommentService, IssueService, RepoService, RunService, RunnerJobService,
};

impl Engine {
    /// Say on the task, once, that a status has passed between the same two
    /// agents for the configured rounds. Only counts: whether the findings are
    /// the same is for the agents and the people reading to say.
    pub(super) async fn notice_rounds(&self, issue: &Issue, cap: i64) -> Result<()> {
        let rounds = self
            .round_cap(issue.workspace_id, issue.status_enum())
            .await?;
        if issue.turns_used != rounds * 2 || issue.turns_used >= cap {
            return Ok(());
        }
        let names = RunService::new(&self.db).last_two_agents(issue.id).await?;
        let [latest, before] = names.as_slice() else {
            return Ok(());
        };
        if latest == before {
            return Ok(());
        }
        let unit = if rounds == 1 { "round" } else { "rounds" };
        let body = format!(
            "`{}` has passed between {before} and {latest} for {rounds} {unit} (`Rounds: {rounds}`). If the same finding keeps coming back, ask a person with a question instead of repeating it.",
            issue.status_enum().title(),
        );
        // A start that is refused spends no turn, so the next dispatch meets the
        // same count: the notice is posted once per wording, not once per sweep.
        if CommentService::new(&self.db)
            .server_said(issue.id, &body)
            .await?
        {
            return Ok(());
        }
        let _ = self
            .comment(
                issue.id,
                hulahoop_core::AuthorType::Server,
                None,
                &body,
                false,
            )
            .await;
        Ok(())
    }

    /// Start the tasks that were waiting for this agent's probe.
    pub async fn retry_owed_turns(&self, repo_id: Uuid, agent_id: Uuid) -> Result<()> {
        let rows = IssueService::new(&self.db)
            .workable_in_repo(repo_id)
            .await?;
        for issue_id in rows {
            let issue = match IssueService::new(&self.db).get(issue_id).await {
                Ok(issue) => issue,
                Err(_) => continue,
            };
            // Only a task whose next turn belongs to this agent: a probe passing
            // must not push somebody else's task forward.
            let named = match self.next_turn_agent(&issue).await {
                Ok(named) => named,
                Err(_) => continue,
            };
            let owed = match self
                .agent_for_name(issue.workspace_id, named.as_deref())
                .await
            {
                Ok(owed) => owed,
                Err(_) => continue,
            };
            match owed {
                Some(id) if id == agent_id => {
                    let _ = Box::pin(self.dispatch_if_agent_owns(&issue)).await;
                }
                // `Any agent` means the project's binding, which may be this one.
                None => {
                    let _ = Box::pin(self.dispatch_if_agent_owns(&issue)).await;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Record a run the server could not finish, mark it failed, and refund its turn.
    pub async fn finish_server_error(
        &self,
        issue_id: Uuid,
        agent_id: Uuid,
        error: &str,
        run_id: Uuid,
    ) -> Result<()> {
        let message = format!("the server could not finish this run: {error}");
        let run = RunService::new(&self.db).get(run_id).await?;
        let usage = self.run_usage(&run, None).await;
        RunService::new(&self.db)
            .end_without_report(
                run_id,
                "failed",
                &message,
                Some(StopKind::ServerError.as_str()),
                None,
            )
            .await?;
        persist_run_metrics(
            &self.db,
            &run,
            &usage,
            Some(StopKind::ServerError),
            Some(&message),
        )
        .await?;
        // Read so the failure is on record beside the others; what follows a
        // server error does not change with the reading.
        self.read_failed_run(&run, Ended::default()).await;
        self.publish_diff(run_id);
        self.comment(
            issue_id,
            hulahoop_core::AuthorType::Server,
            None,
            &format!("{message}\n\nThe turn was given back, so this did not cost the task one of its turns."),
            false,
        )
        .await?;
        self.refund_turn(issue_id, agent_id).await;
        Ok(())
    }

    /// Give a turn back.
    ///
    /// A turn is spent when a run is dispatched. If the server then fails while
    /// finishing that run — a rule that does not hold for this workflow, a column
    /// that is null where a value was assumed — the agent never got to act, so
    /// the turn it spent has to return, or a cap of six becomes a cap of five.
    ///
    /// Only the count returns: `turn_served` is a non-null JSON list, and
    /// setting it to null (as this once did) failed the whole update, so no
    /// turn ever came back.
    pub async fn refund_turn(&self, issue_id: Uuid, agent_id: Uuid) {
        if let Err(error) = IssueService::new(&self.db).refund_turn(issue_id).await {
            tracing::warn!(%issue_id, %agent_id, %error, "could not give a turn back");
        }
    }

    /// Queue a probe for this agent against every repository in its workspace.
    ///
    /// A probe answers "can this command line start in this repo", so it belongs
    /// to the moment a command line changes, not to the moment work arrives: an
    /// agent saved with a working harness should never make a task wait on one.
    pub async fn probe_everywhere(&self, agent_id: Uuid) -> Result<usize> {
        let agent = AgentService::new(&self.db).get(agent_id).await?;
        AgentService::new(&self.db)
            .forget_preflights(agent_id)
            .await?;
        let repos = RepoService::new(&self.db)
            .ids_in_workspace(agent.workspace_id)
            .await?;
        for repo_id in &repos {
            let pending = RunnerJobService::new(&self.db)
                .preflight_pending(*repo_id, agent_id)
                .await?;
            if !pending {
                RunnerJobService::new(&self.db)
                    .queue(
                        *repo_id,
                        None,
                        "preflight",
                        serde_json::json!({
                            "agent_id": agent_id,
                            "adapter": agent.adapter,
                            "model": agent.model,
                        }),
                    )
                    .await?;
            }
        }
        Ok(repos.len())
    }
}
