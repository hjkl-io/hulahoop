//! One pull request read live from GitHub, with its gate.

use anyhow::{anyhow, Result};
use hulahoop_core::IssueStatus;
use serde_json::Value;
use uuid::Uuid;

use super::reading::is_merged;
use super::upkeep::AskedNow;
use super::{
    ci_state, gate, review, Gate, LinkedRepo, MergeMethod, MergeableState, PullRequest,
    PullRequestDetail,
};
use crate::engine::Engine;
use crate::github::Github;
use crate::services::{IssueService, PullRequestService, RunService};

impl Engine {
    /// One pull request, read live from GitHub: its files, comments, reviews
    /// and checks, which merge methods the repository accepts, and which of
    /// the person's buttons are on. Also refreshes the cached row, so the list
    /// agrees with what the person just saw.
    pub async fn pull_request_detail(
        &self,
        repo_id: Uuid,
        number: i64,
    ) -> Result<Option<PullRequestDetail>> {
        let Some(repo) = self.linked_repo(repo_id).await? else {
            return Ok(None);
        };
        let login = self.token_row().await?.map(|row| row.login);
        let read = self
            .read_github(&repo, |github| {
                let (repo, login) = (repo.clone(), login.clone());
                async move {
                    self.read_detail(&github, &repo, number, login.as_deref())
                        .await
                }
            })
            .await?;
        let can_delete_branch = self.branch_left(&repo, &read.fresh.pull).await;
        let detail = self
            .detail_out(repo_id, number, read, login.as_deref(), can_delete_branch)
            .await?;
        Ok(Some(detail))
    }

    /// Everything a pull request's detail shows, read from GitHub at once: the
    /// pull request with its gate, its files and its line comments.
    pub(super) async fn read_detail(
        &self,
        github: &Github,
        repo: &LinkedRepo,
        number: i64,
        login: Option<&str>,
    ) -> Result<DetailRead> {
        let (o, r) = (repo.owner.as_str(), repo.name.as_str());
        let (fresh, files, comments) = futures::try_join!(
            self.fresh_pull(github, repo, number, login),
            github.pull_files(o, r, number),
            github.review_comments(o, r, number),
        )?;
        Ok(DetailRead {
            fresh,
            files,
            comments,
        })
    }

    /// The pull request as GitHub has it right now, with what the gate needs:
    /// reviews, CI, the merge methods the repository allows and the linked
    /// task. Refreshes the cached row on the way, so the list agrees.
    pub(super) async fn fresh_pull(
        &self,
        github: &Github,
        repo: &LinkedRepo,
        number: i64,
        login: Option<&str>,
    ) -> Result<Fresh> {
        let (o, r) = (repo.owner.as_str(), repo.name.as_str());
        let pull = github.pull(o, r, number).await?;
        let head = pull["head"]["sha"].as_str().unwrap_or_default().to_string();
        let open = pull["state"].as_str() == Some("open") && !is_merged(&pull);
        let wait = if open {
            Some(self.rerun_wait(github, repo, number, &head).await?)
        } else {
            None
        };
        let behind = async {
            if open {
                self.read_behind_by(github, repo, &pull).await
            } else {
                Ok(None)
            }
        };
        let (reviews, runs, combined, settings, behind_by) = futures::try_join!(
            github.reviews(o, r, number),
            github.check_runs(o, r, &head),
            github.combined_status(o, r, &head),
            github.repo(o, r),
            behind,
        )?;
        let ci = match wait {
            Some(wait) => {
                self.settle_rerun_wait(wait, ci_state(&runs, &combined))
                    .await?
            }
            None => ci_state(&runs, &combined),
        };
        // The conflict check is stored too, so the list shows what the person
        // just saw; the gate reads it back from the row.
        let asked = AskedNow {
            ci: Some(ci),
            mergeable: Some(MergeableState::from_github(&pull["mergeable"])),
            behind_by,
        };
        let merge_methods = merge_methods(&settings);
        let (pull_request, gate) = self
            .store_and_gate(repo, &pull, &reviews, &merge_methods, asked, login)
            .await?;
        Ok(Fresh {
            pull,
            reviews,
            runs,
            combined,
            merge_methods,
            pull_request,
            gate,
        })
    }

    /// Works the gate out again on what `fresh` holds now, after a write such
    /// as a review changed it. What was not asked again (CI, the conflict
    /// check, the count behind the base) keeps what the row has.
    pub(super) async fn regate(
        &self,
        repo: &LinkedRepo,
        fresh: &mut Fresh,
        login: Option<&str>,
    ) -> Result<()> {
        let (pull_request, gate) = self
            .store_and_gate(
                repo,
                &fresh.pull,
                &fresh.reviews,
                &fresh.merge_methods,
                AskedNow::default(),
                login,
            )
            .await?;
        fresh.pull_request = pull_request;
        fresh.gate = gate;
        Ok(())
    }

    /// Stores what was read into the cached row and works out the gate on it,
    /// the one place both a fresh read and [`Engine::regate`] get their gate.
    async fn store_and_gate(
        &self,
        repo: &LinkedRepo,
        pull: &Value,
        reviews: &[Value],
        methods: &[MergeMethod],
        asked: AskedNow,
        login: Option<&str>,
    ) -> Result<(PullRequest, Gate)> {
        let number = pull["number"].as_i64().unwrap_or_default();
        let before = PullRequestService::new(&self.db)
            .find(repo.id, number)
            .await?;
        self.store_pull(repo, pull, review(pull, reviews), asked, before.as_ref())
            .await?;
        let pull_request = self
            .load_pull(repo.id, number)
            .await?
            .ok_or_else(|| anyhow!("pull request #{number} vanished from the cache"))?;
        let task = self.task_merge_block(repo.id, number).await?;
        let gate = gate(login, &pull_request, methods, task.as_deref());
        Ok((pull_request, gate))
    }

    /// Why the task linked to a pull request is not ready for it to merge:
    /// an agent still working on it, or a task that never reached review.
    /// A task already done is fine, as is a pull request with no task.
    async fn task_merge_block(&self, repo_id: Uuid, number: i64) -> Result<Option<String>> {
        let Some(issue) = IssueService::new(&self.db)
            .find_by_pull_request(repo_id, number)
            .await?
        else {
            return Ok(None);
        };
        if RunService::new(&self.db).live_on(issue.id).await?.is_some() {
            return Ok(Some(format!(
                "An agent is still working on {}",
                issue.issue_key
            )));
        }
        Ok(match issue.status_enum() {
            IssueStatus::InReview | IssueStatus::Done => None,
            _ => Some(format!(
                "Move {} to In review before merging",
                issue.issue_key
            )),
        })
    }
}

/// One pull request read fresh from GitHub, with its gate. See
/// [`Engine::fresh_pull`].
pub(super) struct Fresh {
    pub(super) pull: Value,
    pub(super) reviews: Vec<Value>,
    pub(super) runs: Vec<Value>,
    pub(super) combined: Value,
    pub(super) merge_methods: Vec<MergeMethod>,
    pub(super) pull_request: PullRequest,
    pub(super) gate: Gate,
}

/// What a pull request's detail is built from, as read from GitHub. See
/// [`Engine::read_detail`].
pub(super) struct DetailRead {
    pub(super) fresh: Fresh,
    pub(super) files: Vec<Value>,
    pub(super) comments: Vec<Value>,
}

/// The merge methods the repository accepts, from its settings.
fn merge_methods(settings: &Value) -> Vec<MergeMethod> {
    [
        ("allow_merge_commit", MergeMethod::Merge),
        ("allow_squash_merge", MergeMethod::Squash),
        ("allow_rebase_merge", MergeMethod::Rebase),
    ]
    .into_iter()
    // A token that cannot administer the repository may not be told; GitHub's
    // default then is that every method is allowed.
    .filter(|(key, _)| settings[key].as_bool().unwrap_or(true))
    .map(|(_, method)| method)
    .collect()
}
