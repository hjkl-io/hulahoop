//! Which comments of a task were posted to its hub issue, through GraphQL. A
//! thread that asks each comment for its `postedToHub` costs one query.

use crate::engine::Engine;
use crate::services::hub_issue_comments::HubCommentMap;
use crate::services::HubIssueCommentService;
use anyhow::Error;
use async_graphql::dataloader::{DataLoader, Loader};
use async_graphql::Context;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

/// The key for the hub comment a comment is.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct HubCommentOf(pub Uuid);

/// Reads the hub comments of many comments at once. It keeps no cache, so every
/// request reads what is stored now.
pub struct HubCommentLoader {
    engine: Arc<Engine>,
}

impl HubCommentLoader {
    /// A loader reading through `engine`'s database.
    pub fn new(engine: Arc<Engine>) -> Self {
        Self { engine }
    }
}

impl Loader<HubCommentOf> for HubCommentLoader {
    type Value = HubCommentMap;
    type Error = Arc<Error>;

    async fn load(
        &self,
        keys: &[HubCommentOf],
    ) -> Result<HashMap<HubCommentOf, HubCommentMap>, Arc<Error>> {
        let comments: Vec<Uuid> = keys.iter().map(|key| key.0).collect();
        let ties = HubIssueCommentService::new(&self.engine.db)
            .of_comments(&comments)
            .await?;
        Ok(ties
            .into_iter()
            .map(|(comment, tie)| (HubCommentOf(comment), tie))
            .collect())
    }
}

/// Whether the comment was posted from its task to the task's hub issue,
/// batched with the other comments of the request.
pub async fn posted(ctx: &Context<'_>, id: Uuid) -> async_graphql::Result<bool> {
    let tie = ctx
        .data_unchecked::<DataLoader<HubCommentLoader>>()
        .load_one(HubCommentOf(id))
        .await?;
    Ok(tie.is_some_and(|tie| tie.posted()))
}
