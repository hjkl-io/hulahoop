//! What changes on a milestone or on a task's choice of one after the first
//! round, and what the hub is told of it.

use super::milestone_world::{milestone_calls, milestone_titles};
use super::world::{two_way_world, SyncWorld, STRANGER};
use crate::services::IssueService;
use uuid::Uuid;

/// A published task of the milestone `Beta` and the number of its issue.
async fn published(w: &SyncWorld) -> (Uuid, i64) {
    let task = w.planned_task("It wobbles", "Badly.").await.id;
    w.round().await;
    let link = w.link_of(task).await.expect("it was published");
    (task, link.number)
}

/// The task a stranger's issue 8 became.
async fn came_in(w: &SyncWorld) -> Uuid {
    w.hub()
        .file_issue(8, "It wobbles", Some("Badly."), STRANGER);
    w.round().await;
    w.link(8).await.issue_id
}

fn renames(w: &SyncWorld) -> usize {
    let calls = milestone_calls(w.hub());
    calls
        .iter()
        .filter(|call| **call == "rename_milestone")
        .count()
}

/// The name last sent of each of the repository's milestones.
async fn sent_titles(w: &SyncWorld) -> Vec<String> {
    let rows = w.hub_milestones_of(w.base.repo).await;
    rows.into_iter().map(|row| row.title).collect()
}

#[tokio::test]
async fn a_renamed_milestone_is_renamed_on_the_hub_once() {
    let w = two_way_world().await;
    let (_, number) = published(&w).await;
    let before = w.hub().issue(number).milestone;
    w.rename(w.milestone().await, "Gamma").await;
    assert_eq!(renames(&w), 0, "a rename itself sends nothing");
    w.round().await;
    w.round().await;
    assert_eq!(renames(&w), 1);
    assert_eq!(milestone_titles(w.hub()), ["Gamma"]);
    assert_eq!(sent_titles(&w).await, ["Gamma"]);
    assert_eq!(w.hub().issue(number).milestone, before);
    assert_eq!(w.writes(), ["create_issue"]);
}

#[tokio::test]
async fn a_rename_to_a_name_the_hub_holds_is_tried_again_each_round() {
    let w = two_way_world().await;
    published(&w).await;
    let beta = w.hub_milestone("Beta").number;
    let taken = w.hub().file_milestone("Gamma");
    w.rename(w.milestone().await, "Gamma").await;
    let later = w.planned_task("Later", "").await.id;
    w.round().await;
    assert_eq!(
        w.problem().await.as_deref(),
        Some("the milestone `Beta` was not renamed to `Gamma`: Memory refused rename_milestone (422): Validation Failed")
    );
    assert_eq!(sent_titles(&w).await, ["Beta"]);
    let link = w.link_of(later).await.expect("publishing went on");
    assert_eq!(w.hub().issue(link.number).milestone, Some(beta));

    w.hub().delete_milestone(taken);
    w.round().await;
    assert_eq!(renames(&w), 2);
    assert_eq!(milestone_titles(w.hub()), ["Gamma"]);
    assert_eq!(sent_titles(&w).await, ["Gamma"]);
    assert_eq!(w.problem().await, None);
}

#[tokio::test]
async fn a_name_a_rename_frees_can_be_taken_in_the_same_round() {
    let w = two_way_world().await;
    published(&w).await;
    w.rename(w.milestone().await, "Gamma").await;
    let next = w.milestone_named("Beta").await;
    let task = w.task_in(w.base.repo, "Next", next).await.id;
    w.round().await;
    assert_eq!(w.problem().await, None);
    assert_eq!(milestone_titles(w.hub()), ["Gamma", "Beta"]);
    let link = w.link_of(task).await.expect("it was published");
    let beta = w.hub_milestone("Beta").number;
    assert_eq!(w.hub().issue(link.number).milestone, Some(beta));
}

#[tokio::test]
async fn a_milestone_deleted_on_the_hub_does_not_stop_the_others() {
    let w = two_way_world().await;
    published(&w).await;
    w.hub().delete_milestone(w.hub_milestone("Beta").number);
    w.rename(w.milestone().await, "Gamma").await;
    let other = w.milestone_named("Other").await;
    let task = w.task_in(w.base.repo, "Ours", other).await.id;
    w.round().await;
    assert_eq!(
        w.problem().await.as_deref(),
        Some("the milestone `Beta` was not renamed to `Gamma`: Memory refused rename_milestone (404): Not Found")
    );
    let link = w.link_of(task).await.expect("it was published");
    let number = w.hub_milestone("Other").number;
    assert_eq!(w.hub().issue(link.number).milestone, Some(number));
}

#[tokio::test]
async fn a_task_without_its_milestone_leaves_it_and_another_one_takes_it() {
    let w = two_way_world().await;
    let (task, number) = published(&w).await;
    let before = w.hub().issue(number);
    assert!(before.milestone.is_some());
    w.give(task, None).await;
    w.round().await;
    let detached = w.hub().issue(number);
    assert_eq!(detached.milestone, None);
    assert_eq!(detached.state, "open");
    assert_eq!(
        (&detached.title, &detached.body),
        (&before.title, &before.body)
    );
    let link = w.link_of(task).await.expect("it stays published");
    assert_eq!(link.milestone_number, None);
    assert_eq!(link.hub_updated_at, detached.updated_at);
    assert_eq!(w.writes(), ["create_issue", "change_issue"]);

    for title in ["Gamma", "Delta"] {
        w.give(task, Some(w.milestone_named(title).await)).await;
        w.round().await;
        let wanted = Some(w.hub_milestone(title).number);
        assert_eq!(w.hub().issue(number).milestone, wanted, "{title}");
        assert_eq!(w.link_of(task).await.unwrap().milestone_number, wanted);
    }
    assert_eq!(w.writes().len(), 4, "one write for each choice");
    assert_eq!(milestone_titles(w.hub()), ["Beta", "Gamma", "Delta"]);
}

#[tokio::test]
async fn an_issue_from_the_hub_shows_the_milestone_its_task_is_given() {
    let w = two_way_world().await;
    let task = came_in(&w).await;
    w.give(task, Some(w.milestone().await)).await;
    w.round().await;
    let issue = w.hub().issue(8);
    let number = w.hub_milestone("Beta").number;
    assert_eq!(issue.milestone, Some(number));
    assert_eq!(issue.title, "It wobbles");
    assert_eq!(issue.body.as_deref(), Some("Badly."));
    let link = w.link(8).await;
    assert_eq!(link.milestone_number, Some(number));
    assert_eq!(link.hub_updated_at, issue.updated_at);
    assert_eq!(link.created_by, "hub");
    assert_eq!(w.writes(), ["change_issue"]);
}

#[tokio::test]
async fn a_milestone_somebody_chose_on_the_hub_is_not_taken_off() {
    let w = two_way_world().await;
    let theirs = w.hub().file_milestone("Theirs");
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.hub().place_issue(8, Some(theirs));
    w.round().await;
    w.round().await;
    assert_eq!(w.link(8).await.milestone_number, None);
    assert_eq!(w.hub().issue(8).milestone, Some(theirs));
    assert_eq!(w.writes(), [""; 0]);
}

#[tokio::test]
async fn a_milestone_changed_on_the_hub_is_neither_read_nor_put_back() {
    let w = two_way_world().await;
    let (task, number) = published(&w).await;
    let attached = w.link_of(task).await.unwrap().milestone_number;
    assert!(attached.is_some());
    w.hub().place_issue(number, None);
    w.round().await;
    w.round().await;
    let link = w.link_of(task).await.unwrap();
    assert_eq!(
        link.hub_updated_at,
        w.hub().issue(number).updated_at,
        "the change was read"
    );
    assert_eq!(link.milestone_number, attached);
    assert_eq!(w.task(task).await.milestone_id, Some(w.milestone().await));
    assert_eq!(w.hub().issue(number).milestone, None);
    assert_eq!(w.writes(), ["create_issue"]);
}

/// A parent that came in from the hub and was split works in no repository.
#[tokio::test]
async fn a_linked_task_without_a_repository_is_attached_through_its_link() {
    let w = two_way_world().await;
    let task = came_in(&w).await;
    let project = w.task(task).await.project_id;
    IssueService::new(&w.base.engine.db)
        .move_to(task, project, None)
        .await
        .unwrap();
    w.give(task, Some(w.milestone().await)).await;
    w.round().await;
    let number = w.hub_milestone("Beta").number;
    assert_eq!(w.hub().issue(8).milestone, Some(number));
    assert_eq!(w.link(8).await.milestone_number, Some(number));
}

/// The answer to the attach shows the edit; taking its time would hide it.
#[tokio::test]
async fn an_edit_made_while_the_issue_is_attached_is_still_followed() {
    let w = two_way_world().await;
    let task = came_in(&w).await;
    w.give(task, Some(w.milestone().await)).await;
    w.hub()
        .interrupt_next_change(|issue| issue.title = "It wobbles a lot".into());
    w.round().await;
    assert!(w.hub().issue(8).milestone.is_some());
    assert_eq!(w.hub().issue(8).title, "It wobbles a lot");
    w.round().await;
    assert_eq!(w.task(task).await.title, "It wobbles a lot");
    assert_eq!(w.writes(), ["change_issue"]);
}

#[tokio::test]
async fn a_close_made_while_the_issue_is_detached_is_still_noted() {
    let w = two_way_world().await;
    let (task, number) = published(&w).await;
    w.give(task, None).await;
    w.hub()
        .interrupt_next_change(|issue| issue.state = "closed".into());
    w.round().await;
    assert_eq!(w.hub().issue(number).milestone, None);
    w.round().await;
    assert_eq!(w.link_of(task).await.unwrap().state, "closed");
    assert_eq!(w.said(task).await.len(), 1, "the close is noted");
}
