//! A task's comments, and the comment that sends the work back.

use crate::engine::*;
use crate::model::Issue;
use crate::services::comments::NewComment;
use crate::services::{CommentService, IssueService};

impl Engine {
    pub async fn comment(
        &self,
        issue_id: Uuid,
        author: hulahoop_core::AuthorType,
        author_id: Option<&str>,
        body: &str,
        pinned: bool,
    ) -> Result<Uuid> {
        self.comment_on_run(issue_id, author, author_id, body, pinned, None)
            .await
    }

    /// A comment that came out of a run: the run's summary, its question, a
    /// reviewer's rejection, the pull request it opened. Linking the run lets a
    /// reader jump from what was said to the transcript that said it.
    pub async fn comment_on_run(
        &self,
        issue_id: Uuid,
        author: hulahoop_core::AuthorType,
        author_id: Option<&str>,
        body: &str,
        pinned: bool,
        run_id: Option<Uuid>,
    ) -> Result<Uuid> {
        let id = CommentService::new(&self.db)
            .add(NewComment {
                issue_id,
                author_type: author.as_str(),
                author_id,
                body,
                pinned,
                run_id,
                answers: None,
                replies: None,
            })
            .await?;
        if pinned {
            IssueService::new(&self.db)
                .pin_comment(issue_id, id)
                .await?;
        }
        Ok(id)
    }

    /// A person sends the work back: what they asked for becomes a comment the
    /// Developer reads, and the task returns to In progress so it is reworked.
    /// The same path serves the task screen and a pull request review.
    pub async fn request_changes(&self, issue_id: Uuid, body: &str) -> Result<Issue> {
        self.request_changes_as(issue_id, body, None).await
    }

    /// [`Self::request_changes`] on behalf of a person, who is named on the
    /// comment and recorded on the move.
    pub async fn request_changes_as(
        &self,
        issue_id: Uuid,
        body: &str,
        actor: Option<Uuid>,
    ) -> Result<Issue> {
        self.comment(
            issue_id,
            hulahoop_core::AuthorType::Human,
            actor.map(|id| id.to_string()).as_deref(),
            body,
            false,
        )
        .await?;
        self.transition_as(issue_id, IssueEvent::RequestChanges, actor)
            .await
    }
}
