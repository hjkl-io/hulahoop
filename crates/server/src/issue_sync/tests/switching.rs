//! Off brings nothing in, and turning it on again carries on from where the
//! sync stopped.

use super::world::{quiet_world, sync_world, STRANGER};
use crate::issue_sync::IssueSync;
use crate::services::RepoService;

#[tokio::test]
async fn nothing_comes_in_while_the_repository_is_off() {
    let w = quiet_world().await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.round().await;
    w.set(IssueSync::Off).await;
    w.round().await;
    assert_eq!(w.tasks().await.len(), 0);
    assert!(!w.hub().calls().contains(&"issues_since"));
    assert_eq!(w.find_sync().await, None, "Off begins nothing");

    w.set(IssueSync::Inbound).await;
    assert!(w.find_sync().await.is_some(), "Inbound begins the sync");
    w.hub().file_issue(9, "It squeaks", None, STRANGER);
    w.round().await;
    assert_eq!(w.titles().await, ["It squeaks"]);
}

#[tokio::test]
async fn inbound_again_brings_in_what_was_filed_in_between() {
    let w = sync_world().await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.round().await;
    let link = w.link(8).await;
    let started = w.sync().await.started_at;

    w.set(IssueSync::Off).await;
    w.hub().file_issue(9, "It squeaks", None, STRANGER);
    w.round().await;
    assert_eq!(w.titles().await, ["It wobbles"]);

    w.set(IssueSync::Inbound).await;
    w.round().await;
    assert_eq!(w.titles().await, ["It wobbles", "It squeaks"]);
    assert_eq!(w.link(8).await, link);
    assert_eq!(w.sync().await.started_at, started);
}

/// A repository can be on Inbound from before there was a poll to begin it.
#[tokio::test]
async fn a_repository_on_inbound_that_never_began_begins_at_its_first_round() {
    let w = quiet_world().await;
    RepoService::new(&w.base.engine.db)
        .set_issue_sync(w.base.repo, IssueSync::Inbound)
        .await
        .unwrap();
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.round().await;
    assert!(w.find_sync().await.is_some(), "the round begins the sync");
    w.hub().file_issue(9, "It squeaks", None, STRANGER);
    w.round().await;
    assert_eq!(w.titles().await, ["It squeaks"]);
}
