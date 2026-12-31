//! The linked repositories and the cached list of their pull requests.

use super::reading::reviewers_to_ask_again;
use super::{
    CiState, LinkedRepo, PullRequest, PullRequestFilter, ReviewState, PROVIDER, SYNCED_AT_KEY,
};
use crate::engine::Engine;
use crate::services::{PullRequestService, RepoService, SettingService};
use anyhow::Result;
use chrono::{DateTime, Utc};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use uuid::Uuid;

impl Engine {
    /// Repositories linked to a project whose remote is on a hub.
    pub(super) async fn linked_repos(&self) -> Result<Vec<LinkedRepo>> {
        let rows = RepoService::new(&self.db).with_remote().await?;
        Ok(rows
            .into_iter()
            .filter_map(|repo| {
                let kind = self.hubs.get(&repo.hub).ok()?;
                let (owner, name) = kind.split_remote(repo.remote_url.as_deref()?)?;
                Some(LinkedRepo {
                    id: repo.id,
                    hub: repo.hub,
                    owner,
                    name,
                })
            })
            .collect())
    }

    pub(super) async fn linked_repo(&self, repo_id: Uuid) -> Result<Option<LinkedRepo>> {
        Ok(self
            .linked_repos()
            .await?
            .into_iter()
            .find(|repo| repo.id == repo_id))
    }

    /// After a rework lands on a pull request, asks the people whose request
    /// for changes it answers to review it again, so GitHub's own lists agree
    /// with Hulahoop's. Asked as the App, which authors agents' pull requests,
    /// or else with the person's token.
    pub async fn ask_for_review_again(&self, repo_id: Uuid, number: i64) -> Result<()> {
        let Some(repo) = self.linked_repo(repo_id).await? else {
            return Ok(());
        };
        let hub = match self.app_hub(&repo).await? {
            Some(hub) => hub,
            None => match self.personal_hub(&repo).await? {
                Some((hub, _)) => hub,
                None => return Ok(()),
            },
        };
        let Some(asker) = hub.reviewer_requests() else {
            return Ok(());
        };
        let (o, r) = (repo.owner.as_str(), repo.name.as_str());
        let (pull, reviews) =
            futures::try_join!(hub.pull(o, r, number), hub.reviews(o, r, number))?;
        let logins = reviewers_to_ask_again(&pull, &reviews);
        if logins.is_empty() {
            return Ok(());
        }
        asker.request_reviewers(o, r, number, &logins).await
    }

    /// The cached pull requests a filter selects, most recently updated first.
    ///
    /// Every filter but `MERGED` shows open pull requests. "Needs my review"
    /// is what GitHub asked the person to review, plus agents' pull requests
    /// nobody has reviewed yet, since an app cannot ask for a reviewer.
    pub async fn pull_requests(&self, filter: PullRequestFilter) -> Result<Vec<PullRequest>> {
        let hubs: HashMap<Uuid, String> = self
            .linked_repos()
            .await?
            .into_iter()
            .map(|repo| (repo.id, repo.hub))
            .collect();
        let rows = PullRequestService::new(&self.db).linked().await?;
        let mut logins = HashMap::new();
        let mut pulls = Vec::new();
        for row in rows {
            let hub = hubs.get(&row.repo_id).map_or(PROVIDER, String::as_str);
            let (me, bot) = match logins.entry(hub) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(unknown) => unknown.insert(self.logins_on(hub).await?),
            };
            let pull = row.into_pull(me.as_deref(), bot.as_deref());
            if selected(filter, &pull, me.as_deref()) {
                pulls.push(pull);
            }
        }
        Ok(pulls)
    }

    /// The person's login and Hulahoop's own on the kind of hub called `hub`,
    /// each when it is known.
    async fn logins_on(&self, hub: &str) -> Result<(Option<String>, Option<String>)> {
        let me = self.token_row(hub).await?.map(|row| row.login);
        Ok((me, self.app_bot_login(hub).await))
    }

    /// When the last sync finished.
    pub async fn pull_requests_synced_at(&self) -> Result<Option<DateTime<Utc>>> {
        let value = SettingService::new(&self.db).get(SYNCED_AT_KEY).await?;
        Ok(value
            .and_then(|text| DateTime::parse_from_rfc3339(&text).ok())
            .map(|at| at.with_timezone(&Utc)))
    }

    /// What the last sync could not do, one sentence per repository.
    pub async fn pull_request_sync_problems(&self) -> Result<Vec<String>> {
        let linked: Vec<Uuid> = self.linked_repos().await?.iter().map(|r| r.id).collect();
        let rows = PullRequestService::new(&self.db).sync_problems().await?;
        Ok(rows
            .into_iter()
            .filter(|(id, _)| linked.contains(id))
            .map(|(_, problem)| problem)
            .collect())
    }

    pub(super) async fn load_pull(
        &self,
        repo_id: Uuid,
        number: i64,
    ) -> Result<Option<PullRequest>> {
        let repo = self.linked_repo(repo_id).await?;
        let hub = repo.as_ref().map_or(PROVIDER, |repo| repo.hub.as_str());
        let (me, bot) = self.logins_on(hub).await?;
        let row = PullRequestService::new(&self.db)
            .find(repo_id, number)
            .await?;
        Ok(row.map(|row| row.into_pull(me.as_deref(), bot.as_deref())))
    }
}

/// Whether `filter` shows `pull` to the person whose login on its hub is `me`.
fn selected(filter: PullRequestFilter, pull: &PullRequest, me: Option<&str>) -> bool {
    let open = pull.state == "open";
    let mine = me.is_some_and(|me| me.eq_ignore_ascii_case(&pull.author_login));
    match filter {
        PullRequestFilter::Open => open,
        PullRequestFilter::NeedsMyReview => {
            open && !pull.draft
                && !mine
                && (pull.review_requested_from_me
                    || (pull.review_state == ReviewState::ReviewRequested
                        && (pull.by_agent || pull.changes_requested > 0)))
        }
        PullRequestFilter::Mine => open && mine,
        PullRequestFilter::ByAgents => open && pull.by_agent,
        PullRequestFilter::FailingCi => open && pull.ci_state == CiState::Failing,
        PullRequestFilter::Merged => pull.merged,
    }
}
