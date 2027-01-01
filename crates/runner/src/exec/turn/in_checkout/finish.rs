//! What the turn left: its commit, its head bookmark and its report.

use super::*;
use crate::exec::turn::ending::{self, Left, Told};
use crate::exec::turn::reminder::read_plan;
use hulahoop_core::diff;
use placed::Placed;
use tree::Tree;

impl Executor {
    /// Describes, formats and publishes the turn's commit, then reports the
    /// run.
    pub(super) async fn finish(
        &self,
        turn: &Turn<'_>,
        placed: &Placed,
        tree: &Tree,
        mut outcome: Outcome,
        scaffold: &mut Option<String>,
    ) -> Result<()> {
        let left = self
            .describe_commit(turn, placed, tree, &mut outcome)
            .await?;
        // A head that fails a format check in CI is a head nobody can merge,
        // so the loop formats the tree before it records the diff.
        tree.in_tree(turn).format(&tree.recorded.format);
        turn.watch.go_on()?;
        turn.watch.meter.disk_after(dir_size(turn.checkout));
        let (told, changed) = publish(turn, placed, tree, &left, scaffold, &mut outcome).await;
        self.report(turn, tree, outcome, told, changed).await
    }

    /// Puts the agent's name on the turn's commit, reads what the turn left,
    /// and gives a commit that can be published its subject.
    async fn describe_commit(
        &self,
        turn: &Turn<'_>,
        placed: &Placed,
        tree: &Tree,
        outcome: &mut Outcome,
    ) -> Result<Left> {
        // The team is named in the workflow, so the commit carries the agent's
        // own name: `Test Author` becomes `hulahoop-dev-test-author`.
        let agent_name = turn.spec["commit_agent_name"].as_str();
        let author_name =
            hulahoop_core::commit_name(turn.spec["commit_app_slug"].as_str(), agent_name);
        let author_email = hulahoop_core::commit_email(
            turn.spec["commit_app_id"].as_str(),
            turn.spec["commit_app_slug"].as_str(),
            agent_name,
        );
        let _turn = placed.mirror_turn.lock().await;
        leave_tracked(&tree.vcs, turn.checkout, &placed.tracked)?;
        tree.vcs.set_working_copy_author(turn.checkout, &author_name, &author_email)
            .with_context(|| {
                format!(
                    "the loop could not take ownership of the commit as {}; refusing to produce a commit under somebody else's name",
                    author_name
                )
            })?;
        // A turn that left the checkout alone publishes no head: the next turn
        // in line still starts from the last head that carried a change.
        let left = ending::left(&tree.vcs, turn.checkout, &placed.base);
        if let Some((kind, error)) = left.error() {
            outcome.stopped(kind, error);
        }
        // A commit with no message cannot be pushed and reads as noise in `jj log`.
        // The author says who; the subject the agent gave the turn says what it
        // changed, so every turn on a task reads differently in the log. A turn
        // that gave none falls back to the task's title.
        if left.publishable() {
            // The title the agent named with `name_commit`; nothing is read
            // from its closing message.
            let named = match self.client.turn_result(turn.run_id).await {
                Ok(result) => result.commit_title.filter(|title| !title.trim().is_empty()),
                Err(error) => {
                    tracing::warn!(%error, run_id = turn.run_id, "could not ask for the turn's commit title");
                    None
                }
            };
            let subject = named.unwrap_or_else(|| {
                turn.spec["issue"]["title"]
                    .as_str()
                    .filter(|title| !title.trim().is_empty())
                    .unwrap_or("Work on the task")
                    .to_string()
            });
            tree.vcs
                .describe_as(turn.checkout, &subject, &author_name, &author_email)
                .with_context(|| "describing the commit")?;
        }
        Ok(left)
    }

    /// Posts the run's completion.
    async fn report(
        &self,
        turn: &Turn<'_>,
        tree: &Tree,
        outcome: Outcome,
        told: Told,
        changed: bool,
    ) -> Result<()> {
        let size = diff::summarize(&told.diff);
        let status = run_status(&outcome);

        let artifact_limit_hit = dir_size(&turn.artifact_dir) > hulahoop_core::ARTIFACT_LIMIT_BYTES;

        self.post_completion(
            turn.run_id,
            turn.watch.meter.attach(json!({
                "status": status,
                "exit_code": outcome.exit_code,
                "error": outcome.error,
                "stop_kind": outcome.stop.map(StopKind::as_str),
                "diff": told.diff,
                "changed_paths": told.paths,
                "commit": if changed { told.commit } else { None },
                "body": outcome.final_text,
                "reminded": outcome.reminded,
                "tried_again": outcome.tried_again,
                "session_expired": outcome.session_expired,
                "plan": read_plan(&turn.artifact_dir),
                "artifact_limit_hit": artifact_limit_hit,
                "commit_name": told.author.0,
                "commit_email": told.author.1,
                "transcript": transcript_tail(&outcome),
                "sandbox": sandbox_report(tree.confine.as_ref()),
                "environment_files": tree.env.defining_files(),
                "additions": size.added,
                "deletions": size.removed,
            })),
        )
        .await?;
        Ok(())
    }
}

/// Sets the head bookmark of a commit that can be published, and abandons the
/// commits nobody needs. Answers what the commit says and whether its head is
/// published.
async fn publish(
    turn: &Turn<'_>,
    placed: &Placed,
    tree: &Tree,
    left: &Left,
    scaffold: &mut Option<String>,
    outcome: &mut Outcome,
) -> (Told, bool) {
    let _turn = placed.mirror_turn.lock().await;
    let mut changed = left.publishable();
    let (told, error) = ending::told(&tree.vcs, turn.checkout, &placed.base);
    if let Some(error) = error {
        if changed {
            outcome.stopped(StopKind::RunnerError, ending::unread(&error));
            changed = false;
        } else {
            tracing::warn!(run_id = turn.run_id, %error, "could not read the turn's commit");
        }
    }

    // The bookmark the server will resolve later. It is created here because
    // only the checkout knows the commit id. A workspace shares the mirror's
    // repository, so the bookmark is already in the mirror; a pull request
    // job pushes it from there.
    if changed {
        let name = format!("issue/{}/head/{}", turn.issue_id, turn.attempt);
        if let Err(error) = tree.vcs.set_bookmark_here(turn.checkout, &name) {
            outcome.stopped(StopKind::RunnerError, ending::unset(&format!("{error:#}")));
            changed = false;
        }
    }

    // The checkout stays: the task's next turn reuses it, build outputs and
    // all, and it goes when the task is merged, closed or cancelled.
    // Scaffolding and empty commits are litter in everybody's `jj log`: the
    // merge only measured the diff, and a turn that changed nothing published
    // nothing, so its working copy has no reason to outlive it. The next turn
    // brings the stale checkout back with `jj workspace update-stale`. A turn
    // that left conflicts, or that jj could not read, published nothing
    // either, but its work stays in its commit for a person to look at. Both go before the run is reported:
    // the server starts the task's next turn the moment it hears, and that
    // turn must find the mirror as this one leaves it.
    if !left.touched() {
        if let Some(commit) = &told.commit {
            let _ = placed.mirror.abandon(commit);
        }
    }
    if let Some(merge) = scaffold.take() {
        let _ = placed.mirror.abandon(&merge);
    }
    (told, changed)
}
