//! A comment on a task posted to the task's hub issue too, so that whoever
//! filed it reads the answer. It is written while the caller waits, by
//! Hulahoop's own login: the hub first, then the comment here and its tie.

use super::poll::{shown_name, write_denied};
use super::publish::body::sent_comment;
use super::IssueSync;
use crate::engine::Engine;
use crate::mentions::{Commenter, Stored};
use crate::model::{Issue, Repo};
use crate::services::hub_issue_comments::NewCommentMap;
use crate::services::hub_issues::{HubIssueLink, BY_HULAHOOP};
use crate::services::{HubIssueCommentService, HubIssueService, IssueService, RepoService};
use anyhow::{bail, Context, Result};
use hulahoop_core::AuthorType;
use uuid::Uuid;

impl Engine {
    /// Whether a comment on the task can be posted to its hub issue: it has one,
    /// and that issue's repository is synced. Whether Hulahoop may write there
    /// is only asked when something is posted.
    pub async fn can_post_to_hub(&self, issue_id: Uuid) -> Result<bool> {
        let link = HubIssueService::new(&self.db).of_issue(issue_id).await?;
        let Some(link) = link else {
            return Ok(false);
        };
        let mode = RepoService::new(&self.db).issue_sync(link.repo_id).await?;
        Ok(mode != IssueSync::Off)
    }

    /// Posts `body` to the task's hub issue and stores it as `by`'s comment;
    /// answers the comment's id. Refused, writing nothing on either side, when
    /// it is blank, when there is no issue to post to and when the hub does not
    /// take it.
    pub(crate) async fn post_comment(
        &self,
        issue_id: Uuid,
        by: Commenter,
        body: &str,
    ) -> Result<Uuid> {
        let body = body.trim();
        if body.is_empty() {
            bail!("a comment needs words");
        }
        let issue = IssueService::new(&self.db).get(issue_id).await?;
        let (link, repo) = self.postable(&issue).await?;
        let stored = self.post_and_store(&issue, &link, &repo, &by, body).await?;

        // The hub holds the comment: an error from here on would make the
        // person send it a second time.
        let acted = self.act_on_mentions(&issue, &by, body, &stored.mentions);
        if let Err(error) = acted.await {
            tracing::warn!(%issue_id, "acting on a posted comment's mentions: {error:#}");
        }
        let names_agent = stored.mentions.iter().any(|named| named.kind == "agent");
        if names_agent && matches!(by, Commenter::Person(_)) {
            self.started_by(issue_id, stored.id).await;
        }
        Ok(stored.id)
    }

    /// The task's link and the repository it names, which decides whether
    /// anything is posted: the task itself may have another by now.
    async fn postable(&self, issue: &Issue) -> Result<(HubIssueLink, Repo)> {
        let link = HubIssueService::new(&self.db).of_issue(issue.id).await?;
        let Some(link) = link else {
            bail!(
                "`{}` has no GitHub issue, so there is nowhere to post this.",
                issue.issue_key
            );
        };
        let repos = RepoService::new(&self.db);
        let repo = repos.get(link.repo_id).await?;
        if repos.issue_sync(repo.id).await? == IssueSync::Off {
            bail!(
                "Issue sync is off for `{}`, so nothing is posted there.",
                shown_name(&repo)
            );
        }
        Ok((link, repo))
    }

    /// Writes the comment on the hub, then here with its tie. No round of the
    /// poll runs in between: it would bring the comment in as somebody else's.
    async fn post_and_store(
        &self,
        issue: &Issue,
        link: &HubIssueLink,
        repo: &Repo,
        by: &Commenter,
        body: &str,
    ) -> Result<Stored> {
        let _running = self.issue_sync.running.lock().await;
        let reached = self.reach(repo).await?;
        let round = reached.round(repo)?;
        let allowed = round.login.may_write_issues(round.owner, round.name);
        if !allowed.await? {
            bail!(write_denied(repo));
        }
        let text = sent_comment(body, &self.signature(by).await?);
        let posted = round
            .hub
            .comment_on_issue(round.owner, round.name, link.number, &text)
            .await
            .context("The comment was not posted to GitHub, and was not stored here")?;

        let stored = self
            .store_comment(issue, by, body, None)
            .await
            .context("The comment is on GitHub, but could not be stored here")?;
        let tie = NewCommentMap {
            comment_id: stored.id,
            issue_id: issue.id,
            repo_id: link.repo_id,
            hub_ref: &posted.id,
            created_by: BY_HULAHOOP,
            author_login: round.bot_login.as_deref().unwrap_or_default(),
            outside: false,
        };
        if let Err(error) = HubIssueCommentService::map_in(&self.db.orm, tie).await {
            tracing::warn!(issue_id = %issue.id, "tying a posted comment to {}: {error:#}", posted.id);
        }
        Ok(stored)
    }

    /// The name a posted comment is signed with.
    async fn signature(&self, by: &Commenter) -> Result<String> {
        match by {
            Commenter::Person(author) => {
                let author = author.map(|id| id.to_string());
                self.author_name(AuthorType::Human.as_str(), author.as_deref())
                    .await
            }
            Commenter::Lumi { .. } => Ok("Lumi".into()),
        }
    }
}
