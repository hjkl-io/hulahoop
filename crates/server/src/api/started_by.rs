//! The comment a run is handed as `started_by`: the person's comment or
//! answer that started its turn, which the turn opens by replying to.

use crate::engine::Engine;
use crate::model::Run;
use crate::services::CommentService;
use hulahoop_core::runspec::CommentInput;
use hulahoop_core::AuthorType;

/// The comment `run` is stamped with, as its input reads it; `None` for a
/// run with no stamp, when the comment is gone, or when it was written on the
/// hub: that is not a person's word to reply to.
pub(crate) async fn run_started_by(
    engine: &Engine,
    run: &Run,
) -> anyhow::Result<Option<CommentInput>> {
    let Some(comment_id) = run.reply_to_comment_id else {
        return Ok(None);
    };
    let comments = CommentService::new(&engine.db);
    let Some(comment) = comments.find(comment_id).await? else {
        return Ok(None);
    };
    if comment.author_type == AuthorType::Hub.as_str() {
        return Ok(None);
    }
    Ok(Some(CommentInput {
        author: engine
            .author_name(&comment.author_type, comment.author_id.as_deref())
            .await?,
        body: comment.body,
        created_at: comments.created_at(comment_id).await?,
        from_outside: None,
    }))
}
