//! Comments on hub issues into comments on their tasks. They are stored and
//! nothing more: a mention in one calls nobody.

use super::poll::{parsed, Round};
use crate::engine::Engine;
use crate::hub::HubIssueComment;
use crate::services::comments::NewComment;
use crate::services::hub_issue_comments::NewCommentMap;
use crate::services::hub_issues::BY_HUB;
use crate::services::{CommentService, HubIssueCommentService, HubIssueService};
use anyhow::Result;
use hulahoop_core::AuthorType;
use sea_orm::TransactionTrait;

impl Engine {
    /// Brings in the comments written since the last round, up to `upto`, the
    /// moment the issues have been read to. A later comment may be on an issue
    /// that has not come in yet, and passing it would lose it. Answers how far
    /// it came and the failure that stopped it there.
    pub(super) async fn import_comments(
        &self,
        round: &Round<'_>,
        upto: Option<&str>,
    ) -> (Option<String>, Result<()>) {
        let Some(upto) = parsed(upto) else {
            return (None, Ok(()));
        };
        let sync = round.sync;
        let since = sync
            .comments_seen_until
            .as_ref()
            .unwrap_or(&sync.started_at);
        let listed = round
            .hub
            .issue_comments_since(round.owner, round.name, Some(since))
            .await;
        let comments = match listed {
            Ok(comments) => comments,
            Err(error) => return (None, Err(error)),
        };
        let mut seen = None;
        for comment in comments {
            let Some(changed) = parsed(comment.updated_at.as_deref()) else {
                continue;
            };
            if changed > upto {
                break;
            }
            if let Err(error) = self.import_comment(round, &comment).await {
                return (seen, Err(error));
            }
            seen = comment.updated_at;
        }
        (seen, Ok(()))
    }

    /// Stores a comment with its tie, unless it is here already or its issue
    /// is no task.
    async fn import_comment(&self, round: &Round<'_>, comment: &HubIssueComment) -> Result<()> {
        let repo = round.repo;
        let known = HubIssueCommentService::new(&self.db)
            .known(repo.id, &comment.id)
            .await?;
        if known {
            return Ok(());
        }
        let link = HubIssueService::new(&self.db)
            .by_number(repo.id, comment.issue_number)
            .await?;
        let Some(link) = link else {
            return Ok(());
        };
        let login = comment.author.login.as_str();
        let outside = self.outsider(round.workspace, &repo.hub, login).await?;

        let tx = self.db.orm.begin().await?;
        let new = NewComment {
            issue_id: link.issue_id,
            author_type: AuthorType::Hub.as_str(),
            author_id: Some(login),
            body: &comment.body,
            pinned: false,
            run_id: None,
            answers: None,
            replies: None,
        };
        let comment_id = CommentService::add_in(&tx, new).await?;
        let tie = NewCommentMap {
            comment_id,
            issue_id: link.issue_id,
            repo_id: repo.id,
            hub_ref: &comment.id,
            created_by: BY_HUB,
            author_login: login,
            outside,
        };
        HubIssueCommentService::map_in(&tx, tie).await?;
        tx.commit().await?;
        Ok(())
    }
}
