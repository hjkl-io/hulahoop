//! The task's checkout, put on the revision the turn starts from.

use super::*;
use crate::exec::turn::start;
use tokio::sync;

/// The task's checkout, put on the revision the turn starts from.
pub(super) struct Placed {
    pub(super) mirror_turn: Arc<sync::Mutex<()>>,
    pub(super) mirror: Vcs,
    /// What the turn's diff is measured from: the carry's base, else the start.
    pub(super) base: String,
    /// The files the carry left in conflict; `None` when nothing was carried.
    pub(super) carried: Option<Vec<String>>,
    /// Whether a failed attempt's changes were brought over.
    pub(super) resumed: bool,
    /// The files the repository tracks under `.hulahoop/`.
    pub(super) tracked: Vec<String>,
    /// Whether the start came from GitHub's copy of the pull request's branch.
    pub(super) from_pull_request: bool,
}

impl Placed {
    /// The files the carry left in conflict.
    pub(super) fn conflicts(&self) -> &[String] {
        self.carried.as_deref().unwrap_or_default()
    }
}

/// Puts the checkout on the turn's start and moves the task's work onto the
/// newest base. Returns the checkout's own `Vcs` beside it, not yet confined.
pub(super) async fn place(turn: &Turn<'_>, scaffold: &mut Option<String>) -> Result<(Placed, Vcs)> {
    // Other tasks' runs share the mirror, and every jj command writes its
    // operation log, so changes to it take turns. The agent's own turn runs
    // without the lock; it only works in this task's checkout.
    let mirror_turn = mirror_lock(turn.repo_path);
    let held = mirror_turn.lock().await;
    // The task's checkout is a workspace of the mirror, reused across its
    // turns; the checkout lock keeps every other turn out of it.
    // Everything after this point asks the checkout.
    let mirror = Vcs::detect(turn.repo_path)?;
    mirror.ensure_vcs()?;
    exclude_own(&mirror)?;
    // A task that was in flight when its repository moved to a fresh mirror
    // can name a revision the mirror never had; its bookmark on the remote,
    // or the repository's base there, is where it picks up instead.
    let repo_base = turn.spec["repo_base_bookmark"].as_str().unwrap_or_default();
    let start = mirror.resolve_first(&[
        turn.start.clone(),
        turn.base_bookmark.clone(),
        on_origin(&turn.base_bookmark),
        on_origin(repo_base),
        repo_base.to_string(),
    ])?;
    if mirror.resolve(&turn.start).ok().as_deref() != Some(start.as_str()) {
        tracing::warn!(run_id = turn.run_id, base = %turn.start, %start, "the start revision is not in the mirror; starting from its bookmark instead");
    }
    let start = start::of_turn(&mirror, turn.spec, start);
    mirror.add_workspace(turn.checkout, &start.revision)?;
    let vcs = Vcs::detect(turn.checkout)?;

    // A rework starts on the previous head; the task lands on the repository's
    // base. Moving the work onto the newest base before the turn keeps the pull
    // request mergeable and leaves conflicts to the agent that understands them.
    let carried = match turn.spec["repo_base_bookmark"].as_str().filter(|b| !b.is_empty()) {
        Some(landing) => match vcs.newest_base(landing) {
            Some(newest) => vcs.carry_onto(turn.checkout, &start.revision, &newest).unwrap_or_else(|error| {
                tracing::warn!(%error, run_id = turn.run_id, "could not move the work onto the newest base");
                None
            }),
            None => None,
        },
        None => None,
    };
    // The scaffolding merge goes before the run is reported, however it
    // ends: the server starts the task's next turn the moment it hears.
    // What a failed attempt at this turn left is brought over after the
    // carry, so it lands on the newest base like the rest of the work.
    let resumed = match turn.spec["unfinished_revision"]
        .as_str()
        .filter(|revision| !revision.is_empty())
    {
        Some(revision) => vcs
            .take_unfinished(turn.checkout, revision)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, run_id = turn.run_id, "could not bring over the failed attempt's changes; starting without them");
                false
            }),
        None => false,
    };
    let tracked = tracked_own(&vcs, turn.checkout);
    *scaffold = carried.as_ref().and_then(|c| c.merge.clone());
    drop(held);
    let base = carried
        .as_ref()
        .map_or(start.revision, |c| c.diff_base.clone());
    let placed = Placed {
        mirror_turn,
        mirror,
        base,
        carried: carried.map(|c| c.conflicts),
        resumed,
        tracked,
        from_pull_request: start.from_pull_request,
    };
    Ok((placed, vcs))
}

impl Executor {
    /// Tells the run's log what placing the checkout did.
    pub(super) async fn say_placed(&self, turn: &Turn<'_>, placed: &Placed) {
        if placed.from_pull_request {
            self.client
                .event(
                    turn.run_id,
                    "stderr",
                    json!({ "line": start::UPDATED_NOTE }),
                )
                .await
                .ok();
        }
        if !placed.tracked.is_empty() {
            self.client
                .event(
                    turn.run_id,
                    "stderr",
                    json!({ "line": tracked_note(placed.tracked.len()) }),
                )
                .await
                .ok();
        }
        if let Some(conflicts) = &placed.carried {
            self.client
                .event(
                    turn.run_id,
                    "rebase",
                    json!({ "onto": turn.spec["repo_base_bookmark"], "conflicts": conflicts }),
                )
                .await
                .ok();
        }
    }
}
