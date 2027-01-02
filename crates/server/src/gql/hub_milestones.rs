//! Where a milestone is on its repositories' hubs, through GraphQL.

use crate::gql::engine;
use crate::model::Milestone;
use crate::services::HubMilestoneService;
use async_graphql::{ComplexObject, Context, SimpleObject};

/// The milestone on one repository's hub that a milestone is.
#[derive(SimpleObject)]
pub struct HubMilestoneRef {
    /// The repository's name.
    pub repository: String,
    /// Its number on the hub.
    pub number: i32,
    /// Its page on the hub.
    pub url: String,
}

#[ComplexObject]
impl Milestone {
    /// The hub milestones it is, one for each repository it was sent to,
    /// oldest first.
    async fn hub_milestones(
        &self,
        ctx: &Context<'_>,
    ) -> async_graphql::Result<Vec<HubMilestoneRef>> {
        let links = HubMilestoneService::new(&engine(ctx).db)
            .of_milestone(self.id)
            .await?;
        links
            .into_iter()
            .map(|(link, repository)| {
                Ok(HubMilestoneRef {
                    repository,
                    number: i32::try_from(link.number)?,
                    url: link.url,
                })
            })
            .collect()
    }
}
