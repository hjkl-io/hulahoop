//! A task's pull request: queueing it, announcing it on the task, and
//! recording a review beside it.

use crate::engine::*;
use crate::services::reviews::NewReview;
use crate::services::{CommentService, ReviewService, RunService, RunnerJobService};

impl Engine {
    /// The pull request the work needs, carrying its newest head.
    ///
    /// A review that approves is the moment the work is ready for a person to read
    /// on GitHub, so approval opens the pull request even when the task stays in its
    /// column. Once it is open, every newer published head is pushed to the same
    /// pull request. The turn named is the newest one that published a head: a
    /// reviewer publishes none, and naming it asks the runner to push a branch that
    /// does not exist. New text an agent gave for the pull request, or a
    /// closing line it did not have, is pushed too, though the head is the one already there.
    pub(in crate::engine) async fn ensure_pull_request(&self, issue: &Issue) -> Result<()> {
        // A task with no repository has nothing to push and nowhere to open a
        // pull request; the transition is the whole handover.
        let Some(repo_id) = issue.repo_id else {
            return Ok(());
        };
        // One push at a time: a job pushes the head it was queued with, and its
        // completion asks again, so a head published meanwhile follows it.
        let jobs = RunnerJobService::new(&self.db);
        if jobs.open_pr_pending(issue.id).await? {
            return Ok(());
        }
        let pushed = jobs.last_push(issue.id).await?;
        let head = RunService::new(&self.db)
            .newest_succeeded(issue.id, true, None)
            .await?;
        let Some(run_id) = head else {
            self.comment(
                issue.id,
                hulahoop_core::AuthorType::Server,
                None,
                "no turn published a head, so there is nothing to open a pull request from.",
                false,
            )
            .await?;
            return Ok(());
        };
        let text = self.pull_text_pin(issue).await?;
        if let Some(pushed) = pushed {
            if pushed.run_id == Some(run_id.to_string()) && pushed.text == text {
                return Ok(());
            }
        }
        RunnerJobService::new(&self.db)
            .queue(
                repo_id,
                Some(issue.id),
                "open_pr",
                serde_json::json!({ "run_id": run_id, "text": text }),
            )
            .await?;
        Ok(())
    }

    /// The agent whose head became the pull request links it on the task, with
    /// what it did, so a person reading the thread finds the PR where the work
    /// was discussed. Posted once per pull request number.
    pub(super) async fn announce_pull_request(
        &self,
        issue_id: Uuid,
        run_id: Option<Uuid>,
        number: i64,
        url: Option<&str>,
    ) -> Result<()> {
        let headline = match url {
            Some(url) => format!("Opened pull request #{number}: {url}"),
            None => format!("Opened pull request #{number}"),
        };
        let already = CommentService::new(&self.db)
            .any_starts_with(issue_id, &format!("Opened pull request #{number}"))
            .await?;
        if already {
            return Ok(());
        }
        let run = match run_id {
            Some(id) => RunService::new(&self.db).get(id).await.ok(),
            None => None,
        };
        let summary = run
            .as_ref()
            .and_then(|run| run.summary.as_deref())
            .map(str::trim)
            .filter(|summary| !summary.is_empty());
        let body = match summary {
            Some(summary) => format!("{headline}\n\n{summary}"),
            None => headline,
        };
        match run {
            Some(run) => {
                self.comment_on_run(
                    issue_id,
                    hulahoop_core::AuthorType::Agent,
                    Some(&run.agent_id.to_string()),
                    &body,
                    false,
                    Some(run.id),
                )
                .await?;
            }
            None => {
                self.comment(
                    issue_id,
                    hulahoop_core::AuthorType::Server,
                    None,
                    &body,
                    false,
                )
                .await?;
            }
        }
        Ok(())
    }

    pub(super) async fn record_review(
        &self,
        issue: &Issue,
        run: &Run,
        payload: &RunCompletion,
    ) -> Result<String> {
        // A reviewer that says nothing reviewed nothing; treat silence as a
        // request for changes so the issue cannot advance on a missing verdict.
        let verdict = payload
            .verdict
            .clone()
            .unwrap_or_else(|| "changes_requested".to_string());
        let reviewed_run_id = self.run_under_review(issue, Some(run.id)).await?;

        ReviewService::new(&self.db)
            .record(NewReview {
                issue_id: issue.id,
                reviewed_run_id,
                reviewer_run_id: run.id,
                verdict: &verdict,
                body: &payload.body,
            })
            .await?;

        // The pull request exists before the review does, so the verdict is posted
        // where a human reads it, not only inside Hulahoop.
        if let (Some(number), Some(repo_id)) = (issue.pr_number, issue.repo_id) {
            RunnerJobService::new(&self.db)
                .queue(
                    repo_id,
                    Some(issue.id),
                    "review_pr",
                    serde_json::json!({
                        "number": number,
                        "verdict": verdict,
                        "body": payload.body,
                    }),
                )
                .await?;
        }

        if verdict == "approved" {
            // Approval is advice the human reads; it does not move the task, and it
            // does put the work where the person reads it: the pull request.
            self.ensure_pull_request(issue).await?;
        } else {
            self.comment_on_run(
                issue.id,
                hulahoop_core::AuthorType::Agent,
                Some(&run.agent_id.to_string()),
                &format!("Reviewer requested changes:\n\n{}", payload.body),
                false,
                Some(run.id),
            )
            .await?;
            let _ = self.transition(issue.id, IssueEvent::RequestChanges).await;
        }
        Ok(verdict)
    }
}
