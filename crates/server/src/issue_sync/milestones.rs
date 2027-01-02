//! Milestones onto the hub: the hub milestone of each milestone a repository's
//! tasks are in, and the issues attached to it. Only a change made here is
//! sent: what somebody does to a milestone on the hub is neither read nor
//! undone.

use super::import::text_hash;
use super::poll::{shown_name, Round};
use super::publish::Failures;
use crate::engine::Engine;
use crate::hub::{HubError, HubIssue, HubMilestone, IssueChange};
use crate::model::Issue;
use crate::services::hub_issues::{HubIssueLink, BY_HUB};
use crate::services::hub_milestones::{HubMilestoneLink, NewHubMilestone};
use crate::services::{HubIssueService, HubMilestoneService, MilestoneService};
use anyhow::{anyhow, Context, Result};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

/// The hub numbers of this repository's milestones, for one round.
pub(super) struct HubNumbers(HashMap<Uuid, i64>);

impl HubNumbers {
    /// The hub milestone of the task's milestone; `None` without one this round.
    pub(super) fn of(&self, task: &Issue) -> Option<i64> {
        self.0.get(&task.milestone_id?).copied()
    }

    fn holds(&self, number: i64) -> bool {
        self.0.values().any(|held| *held == number)
    }
}

/// The time to remember after an issue was attached or detached; `None` when
/// the answer shows somebody changed it since it was read, so that the next
/// read still follows that change.
fn time_to_keep(link: &HubIssueLink, issue: HubIssue) -> Option<String> {
    let text_kept = || {
        let body = issue.body.as_deref().unwrap_or_default();
        link.created_by != BY_HUB || text_hash(&issue.title, body) == link.text_seen
    };
    if issue.state != link.state || !text_kept() {
        return None;
    }
    issue.updated_at
}

impl Engine {
    /// Renames the hub milestones whose milestone was renamed, and finds or
    /// makes one for each of `wanted`. Answers the numbers it has then.
    pub(super) async fn send_milestones(
        &self,
        round: &Round<'_>,
        wanted: &BTreeSet<Uuid>,
        failures: &mut Failures,
    ) -> Result<HubNumbers> {
        let held = HubMilestoneService::new(&self.db)
            .in_repo(round.repo.id)
            .await?;
        // First, so that a name a rename frees can be taken in this round.
        for (link, now) in &held {
            if link.title == *now {
                continue;
            }
            match self.rename_hub_milestone(round, link, now).await {
                // Deleted on the hub, which concerns this milestone only.
                Err(error) if HubError::is_gone(&error) => failures.note(error),
                outcome => failures.take(outcome)?,
            }
        }
        let numbers = held
            .iter()
            .map(|(link, _)| (link.milestone_id, link.number));
        let mut numbers = HubNumbers(numbers.collect());
        self.ensure_milestones(round, wanted, &mut numbers, failures)
            .await?;
        Ok(numbers)
    }

    async fn rename_hub_milestone(
        &self,
        round: &Round<'_>,
        link: &HubMilestoneLink,
        now: &str,
    ) -> Result<()> {
        round
            .hub
            .rename_milestone(round.owner, round.name, link.number, now)
            .await
            .with_context(|| {
                format!("the milestone `{}` was not renamed to `{now}`", link.title)
            })?;
        HubMilestoneService::new(&self.db)
            .set_title(link.milestone_id, link.repo_id, now)
            .await
    }

    /// Adds the number of every wanted milestone that has none yet. The hub's
    /// list is read only when there is one.
    async fn ensure_milestones(
        &self,
        round: &Round<'_>,
        wanted: &BTreeSet<Uuid>,
        numbers: &mut HubNumbers,
        failures: &mut Failures,
    ) -> Result<()> {
        let missing: Vec<Uuid> = wanted
            .iter()
            .filter(|id| !numbers.0.contains_key(id))
            .copied()
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let listed = round.hub.milestones(round.owner, round.name).await;
        let repository = shown_name(round.repo);
        let mut listed = match listed
            .with_context(|| format!("the milestones of `{repository}` were not read"))
        {
            Ok(listed) => listed,
            Err(error) => return failures.take(Err(error)),
        };
        for id in missing {
            let Some(milestone) = MilestoneService::new(&self.db).find(id).await? else {
                continue;
            };
            let title = milestone.title;
            let same = listed.iter().find(|listed| listed.title == title);
            if same.is_some_and(|same| numbers.holds(same.number)) {
                failures.note(anyhow!(
                    "Two milestones are called `{title}`; `{repository}` can hold one of that name on GitHub."
                ));
                continue;
            }
            match self.link_milestone(round, id, &title, same).await {
                Ok(linked) => {
                    numbers.0.insert(id, linked.number);
                    listed.push(linked);
                }
                Err(error) => failures.take(Err(error))?,
            }
        }
        Ok(())
    }

    /// Stores which hub milestone a milestone is: the one that has its name,
    /// or a new one.
    async fn link_milestone(
        &self,
        round: &Round<'_>,
        milestone_id: Uuid,
        title: &str,
        same: Option<&HubMilestone>,
    ) -> Result<HubMilestone> {
        let held = match same {
            Some(same) => same.clone(),
            None => round
                .hub
                .create_milestone(round.owner, round.name, title)
                .await
                .with_context(|| format!("the milestone `{title}` was not created"))?,
        };
        let new = NewHubMilestone {
            milestone_id,
            repo_id: round.repo.id,
            number: held.number,
            url: &held.url,
            title,
        };
        HubMilestoneService::new(&self.db).link(new).await?;
        Ok(held)
    }

    /// Puts each linked issue in its task's milestone, or takes it out when the
    /// task has none. A task whose milestone has no number this round is left
    /// as it is.
    pub(super) async fn attach_issues(
        &self,
        round: &Round<'_>,
        links: &[HubIssueLink],
        tasks: &HashMap<Uuid, Issue>,
        numbers: &HubNumbers,
        failures: &mut Failures,
    ) -> Result<()> {
        for link in links {
            let Some(task) = tasks.get(&link.issue_id) else {
                continue;
            };
            let wanted = numbers.of(task);
            let unknown = wanted.is_none() && task.milestone_id.is_some();
            if unknown || wanted == link.milestone_number {
                continue;
            }
            failures.take(self.attach_issue(round, link, task, wanted).await)?;
        }
        Ok(())
    }

    async fn attach_issue(
        &self,
        round: &Round<'_>,
        link: &HubIssueLink,
        task: &Issue,
        wanted: Option<i64>,
    ) -> Result<()> {
        let change = IssueChange {
            title: None,
            body: None,
            milestone: Some(wanted),
            close: None,
        };
        let number = link.number;
        let issue = round
            .hub
            .change_issue(round.owner, round.name, number, &change)
            .await
            .with_context(|| {
                let missed = match wanted {
                    Some(_) => "put in",
                    None => "taken out of",
                };
                format!(
                    "`{}`'s issue #{number} was not {missed} its milestone",
                    task.issue_key
                )
            })?;
        let updated_at = time_to_keep(link, issue);
        HubIssueService::new(&self.db)
            .set_milestone(link.issue_id, wanted, updated_at.as_deref())
            .await
    }
}
