//! The hub issue a task is, through GraphQL. A list of tasks that asks each
//! for its `hubIssue` costs one query for the whole list.

use crate::engine::Engine;
use crate::services::hub_issues::HubIssueLink;
use crate::services::HubIssueService;
use anyhow::Error;
use async_graphql::dataloader::{DataLoader, Loader};
use async_graphql::{Context, SimpleObject};
use std::collections::HashMap;
use std::num::TryFromIntError;
use std::sync::Arc;
use uuid::Uuid;

/// The issue on the repository's hub that a task is.
#[derive(SimpleObject)]
pub struct HubIssueRef {
    /// Its number on the hub.
    pub number: i32,
    /// Its page on the hub.
    pub url: String,
    /// The login of whoever filed it.
    pub author_login: String,
    /// The side that created it: `hub`, which then owns the task's title and
    /// description, or `hulahoop`.
    pub created_by: String,
    /// `open` or `closed`, as last seen on the hub.
    pub state: String,
    /// It came from outside and no person has accepted it yet.
    pub awaiting_acceptance: bool,
}

impl TryFrom<HubIssueLink> for HubIssueRef {
    type Error = TryFromIntError;

    fn try_from(link: HubIssueLink) -> Result<Self, TryFromIntError> {
        Ok(Self {
            number: i32::try_from(link.number)?,
            awaiting_acceptance: link.awaiting_acceptance(),
            url: link.url,
            author_login: link.author_login,
            created_by: link.created_by,
            state: link.state,
        })
    }
}

/// The key for the hub issue a task is.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct HubIssueOf(pub Uuid);

/// Reads the hub issues of many tasks at once. It keeps no cache, so every
/// request reads what is stored now.
pub struct HubIssueLoader {
    engine: Arc<Engine>,
}

impl HubIssueLoader {
    /// A loader reading through `engine`'s database.
    pub fn new(engine: Arc<Engine>) -> Self {
        Self { engine }
    }
}

impl Loader<HubIssueOf> for HubIssueLoader {
    type Value = HubIssueLink;
    type Error = Arc<Error>;

    async fn load(
        &self,
        keys: &[HubIssueOf],
    ) -> Result<HashMap<HubIssueOf, HubIssueLink>, Arc<Error>> {
        let tasks: Vec<Uuid> = keys.iter().map(|key| key.0).collect();
        let links = HubIssueService::new(&self.engine.db)
            .of_issues(&tasks)
            .await?;
        Ok(links
            .into_iter()
            .map(|(task, link)| (HubIssueOf(task), link))
            .collect())
    }
}

/// The hub issue the task is, batched with the other tasks of the request.
pub async fn of_task(ctx: &Context<'_>, id: Uuid) -> async_graphql::Result<Option<HubIssueRef>> {
    let link = ctx
        .data_unchecked::<DataLoader<HubIssueLoader>>()
        .load_one(HubIssueOf(id))
        .await?;
    Ok(link.map(HubIssueRef::try_from).transpose()?)
}
