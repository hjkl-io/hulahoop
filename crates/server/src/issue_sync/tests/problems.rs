//! What stops a repository's sync is shown on it until a round is clean
//! again, and a rate limit stops every round until it lifts.

use super::world::{quiet_world, sync_world, SyncWorld, STRANGER};
use crate::issue_sync::IssueSync;
use crate::services::repos::NewRepo;
use crate::services::{HubIssueSyncService, RepoService};
use chrono::{TimeDelta, Utc};

const MAY_NOT_READ: &str =
    "Hulahoop's GitHub App may not read issues in `widgets`. Grant it the Issues permission.";

/// How often the hub was asked for issues or comments.
fn reads(w: &SyncWorld) -> usize {
    let calls = w.hub().calls();
    calls
        .iter()
        .filter(|call| ["issues_since", "issue_comments_since"].contains(call))
        .count()
}

#[tokio::test]
async fn a_refusal_is_shown_until_a_clean_round() {
    let w = sync_world().await;
    assert_eq!(w.problem().await, None);
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.hub().refuse_issues(Some(403));
    w.round().await;
    assert_eq!(w.problem().await.as_deref(), Some(MAY_NOT_READ));
    assert!(
        !w.hub().calls().contains(&"issue_comments_since"),
        "comments are not read past issues that were not"
    );

    w.set(IssueSync::Off).await;
    assert_eq!(w.problem().await, None, "nothing is stopped while Off");
    w.set(IssueSync::Inbound).await;

    w.hub().refuse_issues(None);
    w.round().await;
    assert_eq!(w.problem().await, None);
    assert_eq!(w.titles().await, ["It wobbles"], "nothing was lost");
}

#[tokio::test]
async fn any_other_refusal_is_shown_in_its_own_words() {
    let w = sync_world().await;
    w.hub().refuse_issues(Some(502));
    w.round().await;
    assert_eq!(
        w.problem().await.as_deref(),
        Some("Memory refused the issues (502): Forbidden")
    );
}

#[tokio::test]
async fn a_hub_without_issues_is_said_so() {
    let w = sync_world().await;
    w.hub().hide_issues();
    w.round().await;
    assert_eq!(
        w.problem().await.as_deref(),
        Some("The hub that holds `widgets` has no issues to read.")
    );
}

#[tokio::test]
async fn a_repository_no_login_reaches_does_not_stop_the_next_one() {
    let w = quiet_world().await;
    let repos = RepoService::new(&w.base.engine.db);
    // On GitHub, for which no App is stored here.
    let unreachable = repos
        .create(NewRepo {
            project_id: w.base.task().await.project_id.unwrap(),
            name: "gadgets",
            remote_url: "https://github.com/acme/gadgets",
            vcs: "jj",
            base_bookmark: "main",
        })
        .await
        .unwrap();
    // The round takes the oldest first, so the failure comes first.
    w.execute("update repos set created_at = '2020-01-01T00:00:00+00:00' where name = 'gadgets'")
        .await;
    repos
        .set_issue_sync(unreachable, IssueSync::Inbound)
        .await
        .unwrap();
    w.set(IssueSync::Inbound).await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.round().await;

    assert_eq!(w.titles().await, ["It wobbles"]);
    assert_eq!(w.problem().await, None);
    let sync = HubIssueSyncService::new(&w.base.engine.db)
        .get(unreachable)
        .await
        .unwrap()
        .expect("the round begins it");
    assert_eq!(
        sync.problem.as_deref(),
        Some("GitHub is not connected, or its App cannot reach `acme/gadgets`.")
    );
}

#[tokio::test]
async fn nothing_is_asked_while_the_rate_limit_is_in_force() {
    let w = sync_world().await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    let limits = &w.base.engine.github_cache;
    limits.limit_until(Utc::now() + TimeDelta::hours(1));
    w.round().await;
    assert_eq!(reads(&w), 0);
    assert_eq!(w.tasks().await.len(), 0);

    limits.limit_until(Utc::now() - TimeDelta::seconds(1));
    w.round().await;
    assert!(reads(&w) > 0, "it is asked again once the limit lifts");
    assert_eq!(w.titles().await, ["It wobbles"]);
}

#[tokio::test]
async fn a_rate_limit_met_in_a_round_stops_the_next_ones() {
    let w = sync_world().await;
    let until = Utc::now() + TimeDelta::hours(1);
    w.hub().limit_issues(until);
    w.round().await;
    assert_eq!(w.base.engine.github_cache.rate_limited(), Some(until));
    assert_eq!(w.problem().await, None, "a limit is nobody's to fix");

    let asked = reads(&w);
    w.round().await;
    assert_eq!(reads(&w), asked);
}
