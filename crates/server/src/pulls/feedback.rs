//! What is wrong with a pull request, for a rework turn: failing checks and unresolved review comments.

use crate::engine::Engine;
use crate::hub::{CheckDetails, HubCheck, HubChecks, HubPull};
use anyhow::Result;
use futures::future;
use hulahoop_core::runspec::{CheckAnnotation, FailingCheck, PullRequestInput, ReviewCommentInput};
use std::collections::HashMap;
use uuid::Uuid;

/// The notes of every failing check that has some, by the check's id. One
/// that cannot be read leaves its check without them, and a hub that keeps no
/// notes is not asked.
async fn notes_of(
    details: Option<&dyn CheckDetails>,
    owner: &str,
    repo: &str,
    checks: &[HubCheck],
) -> HashMap<i64, Vec<CheckAnnotation>> {
    let Some(details) = details else {
        return HashMap::new();
    };
    let reads = checks
        .iter()
        .filter(|check| is_failing(check) && check.notes > 0)
        .filter_map(|check| check.id)
        .map(|id| async move { (id, details.check_notes(owner, repo, id).await) });
    let mut out = HashMap::new();
    for (id, notes) in future::join_all(reads).await {
        match notes {
            Ok(notes) => {
                out.insert(id, notes);
            }
            Err(error) => tracing::warn!("annotations of check run {id} unreadable: {error:#}"),
        }
    }
    out
}

/// A finished check run that did not succeed. A run still going has not failed.
fn is_failing(check: &HubCheck) -> bool {
    check.status == "completed"
        && !matches!(
            check.conclusion.as_deref(),
            Some("success" | "neutral" | "skipped")
        )
}

fn failing_check(check: &HubCheck, notes: &HashMap<i64, Vec<CheckAnnotation>>) -> FailingCheck {
    FailingCheck {
        name: check.name.clone(),
        conclusion: check.conclusion.clone().unwrap_or_default(),
        url: check.url.clone(),
        title: check.title.clone(),
        summary: check.summary.clone(),
        annotations: check
            .id
            .and_then(|id| notes.get(&id))
            .cloned()
            .unwrap_or_default(),
    }
}

/// The section, or `None` when there is nothing to fix.
fn feedback_from(
    pull: &HubPull,
    checks: &HubChecks,
    notes: &HashMap<i64, Vec<CheckAnnotation>>,
    comments: Vec<ReviewCommentInput>,
) -> Option<PullRequestInput> {
    let checks: Vec<FailingCheck> = checks
        .checks
        .iter()
        .filter(|check| is_failing(check))
        .map(|check| failing_check(check, notes))
        .collect();
    if checks.is_empty() && comments.is_empty() {
        return None;
    }
    Some(PullRequestInput {
        number: pull.number,
        url: pull.url.clone(),
        head_sha: pull.head_sha.clone(),
        checks,
        comments,
        omitted_checks: 0,
        omitted_comments: 0,
    })
}

impl Engine {
    /// What is wrong with a pull request, for the input of a rework turn:
    /// checks that are not passing (with their annotations) and unresolved
    /// review comments, bots included. `None` when nothing is wrong or the
    /// task's repository is not on GitHub. An error means GitHub could not be
    /// read; the caller decides whether that matters.
    pub async fn pull_request_feedback(
        &self,
        repo_id: Uuid,
        number: i64,
    ) -> Result<Option<PullRequestInput>> {
        let Some(repo) = self.linked_repo(repo_id).await? else {
            return Ok(None);
        };
        self.read_hub(&repo, |hub| {
            let (o, r) = (repo.owner.clone(), repo.name.clone());
            async move {
                let pull = hub.pull(&o, &r, number).await?;
                let head = pull.head_sha.as_str();
                let (checks, comments) = futures::try_join!(
                    hub.checks(&o, &r, head),
                    hub.unresolved_comments(&o, &r, number),
                )?;
                let notes = notes_of(hub.check_details(), &o, &r, &checks.checks).await;
                Ok(feedback_from(&pull, &checks, &notes, comments))
            }
        })
        .await
    }
}
