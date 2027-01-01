//! A task's milestone on the hub: one of the same name per repository, found
//! or made, with the tasks' issues in it.

use super::milestone_world::{milestone_calls, milestone_titles};
use super::world::{issue_text, quiet_world, two_way_world, STRANGER};
use crate::hub::tests::memory::BOT;
use crate::issue_sync::IssueSync;

#[tokio::test]
async fn two_tasks_of_one_milestone_share_its_hub_milestone() {
    let w = two_way_world().await;
    let first = w.planned_task("First", "").await.id;
    let second = w.planned_task("Second", "").await.id;
    w.round().await;
    assert_eq!(
        milestone_calls(w.hub()),
        ["milestones", "create_milestone"],
        "the list is read once and one milestone is made"
    );
    let made = w.hub_milestone("Beta");
    for task in [first, second] {
        let link = w.link_of(task).await.expect("it was published");
        let issue = w.hub().issue(link.number);
        assert_eq!(issue.milestone, Some(made.number));
        assert_eq!(link.milestone_number, Some(made.number));
    }
    assert_eq!(
        w.writes(),
        ["create_issue"; 2],
        "an issue is filed in its milestone, not moved there"
    );
    let rows = w.hub_milestones_of(w.base.repo).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].milestone_id, w.milestone().await);
    assert_eq!(rows[0].repo_id, w.base.repo);
    assert_eq!(rows[0].number, made.number);
    assert_eq!(rows[0].url, made.url);
    assert_eq!(rows[0].title, "Beta");
    assert_eq!(w.problem().await, None);
}

#[tokio::test]
async fn a_milestone_with_tasks_in_two_repositories_is_one_in_each() {
    let mut w = two_way_world().await;
    let (other, other_hub) = w.other_repo().await;
    // So that the two hubs number the milestone differently.
    other_hub.file_milestone("Theirs");
    let milestone = w.milestone().await;
    let here = w.task_in(w.base.repo, "Here", milestone).await.id;
    let there = w.task_in(other, "There", milestone).await.id;
    w.round().await;

    assert_eq!(milestone_titles(w.hub()), ["Beta"]);
    assert_eq!(milestone_titles(&other_hub), ["Theirs", "Beta"]);
    for (task, repo, hub, number) in [
        (here, w.base.repo, w.hub(), 1),
        (there, other, &*other_hub, 2),
    ] {
        let link = w.link_of(task).await.expect("it was published");
        assert_eq!(link.repo_id, repo);
        assert_eq!(link.milestone_number, Some(number));
        assert_eq!(hub.issue(link.number).milestone, Some(number));
        let rows = w.hub_milestones_of(repo).await;
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].milestone_id, rows[0].number), (milestone, number));
    }
}

#[tokio::test]
async fn a_hub_milestone_of_the_same_name_is_used_open_or_closed() {
    for closed in [false, true] {
        let w = two_way_world().await;
        w.hub().file_milestone("beta");
        let number = w.hub().file_milestone("Beta");
        if closed {
            w.hub().close_milestone(number);
        }
        let before = w.hub().hub_milestones();
        let task = w.planned_task("Ours", "").await.id;
        w.round().await;
        assert_eq!(milestone_calls(w.hub()), ["milestones"]);
        assert_eq!(w.hub().hub_milestones(), before, "nor is it changed");
        let link = w.link_of(task).await.expect("it was published");
        assert_eq!(w.hub().issue(link.number).milestone, Some(number));
        let rows = w.hub_milestones_of(w.base.repo).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].number, number);
    }
}

#[tokio::test]
async fn a_name_that_differs_only_in_case_is_another_milestone() {
    let w = two_way_world().await;
    w.hub().file_milestone("beta");
    w.planned_task("Ours", "").await;
    w.round().await;
    assert_eq!(milestone_titles(w.hub()), ["beta", "Beta"]);
}

#[tokio::test]
async fn nothing_is_made_or_attached_on_inbound_or_off() {
    for mode in [IssueSync::Inbound, IssueSync::Off] {
        let w = quiet_world().await;
        w.set(IssueSync::Inbound).await;
        w.hub().file_issue(8, "It wobbles", None, STRANGER);
        w.round().await;
        let linked = w.link(8).await;
        w.set(mode).await;
        w.give(linked.issue_id, Some(w.milestone().await)).await;
        w.planned_task("Ours", "").await;
        w.round().await;
        assert_eq!(milestone_calls(w.hub()), [""; 0], "{mode:?}");
        assert_eq!(w.writes(), [""; 0], "{mode:?}");
        assert_eq!(w.hub().hub_milestones(), []);
        assert_eq!(w.hub().issue(8).milestone, None);
        assert_eq!(w.hub_milestones_of(w.base.repo).await, []);
        assert_eq!(w.link(8).await.milestone_number, None);
    }
}

#[tokio::test]
async fn a_second_round_makes_no_call_and_changes_no_row() {
    let w = two_way_world().await;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.round().await;
    let theirs = w.link(8).await.issue_id;
    w.give(theirs, Some(w.milestone().await)).await;
    let ours = w.planned_task("Ours", "").await.id;
    w.round().await;
    let calls = (milestone_calls(w.hub()), w.writes());
    assert_eq!(calls.0, ["milestones", "create_milestone"]);
    assert_eq!(calls.1, ["create_issue", "change_issue"]);
    let rows = w.hub_milestones_of(w.base.repo).await;
    let links = (w.link_of(theirs).await, w.link_of(ours).await);

    // This one moves the read cursor past the issues just written.
    w.round().await;
    let changes = &w.base.engine.db.changes;
    changes.settled().await;
    let mut events = changes.subscribe();
    w.round().await;
    changes.settled().await;
    let mut written = Vec::new();
    while let Ok(change) = events.try_recv() {
        written.extend(change.tables.clone());
    }
    assert!(written.is_empty(), "{written:?}");
    assert_eq!((milestone_calls(w.hub()), w.writes()), calls);
    assert_eq!(w.hub_milestones_of(w.base.repo).await, rows);
    assert_eq!((w.link_of(theirs).await, w.link_of(ours).await), links);
}

/// The hub holds one milestone of a name, and a hub milestone is one of ours.
#[tokio::test]
async fn two_milestones_of_one_name_are_a_problem_and_the_second_waits() {
    let w = two_way_world().await;
    let twin = w.milestone_named("Beta").await;
    let mut waiting = Vec::new();
    for milestone in [w.milestone().await, twin] {
        waiting.push(w.task_in(w.base.repo, "Ours", milestone).await.id);
    }
    for _ in 0..2 {
        w.round().await;
        let mut published = 0;
        for task in &waiting {
            published += usize::from(w.link_of(*task).await.is_some());
        }
        assert_eq!(published, 1);
        assert_eq!(
            w.problem().await.as_deref(),
            Some(
                "Two milestones are called `Beta`; `widgets` can hold one of that name on GitHub."
            )
        );
    }
    let calls = milestone_calls(w.hub());
    let creates = calls.iter().filter(|call| **call == "create_milestone");
    assert_eq!(creates.count(), 1);

    w.rename(twin, "Gamma").await;
    w.round().await;
    for task in waiting {
        assert!(w.link_of(task).await.is_some());
    }
    assert_eq!(w.problem().await, None);
}

#[tokio::test]
async fn a_refused_milestone_leaves_its_tasks_as_they_are() {
    let w = two_way_world().await;
    let moved = w.planned_task("Moved", "").await.id;
    w.round().await;
    let beta = w.hub_milestone("Beta").number;
    w.hub().refuse_milestone_titled("Refused");
    let refused = w.milestone_named("Refused").await;
    w.give(moved, Some(refused)).await;
    let waiting = w.task_in(w.base.repo, "Waiting", refused).await.id;
    let other = w.planned_task("Other", "").await.id;
    w.round().await;
    assert_eq!(w.link_of(waiting).await, None, "not filed without it");
    assert!(w.link_of(other).await.is_some(), "the next task goes on");
    let link = w.link_of(moved).await.unwrap();
    assert_eq!(link.milestone_number, Some(beta));
    assert_eq!(
        w.hub().issue(link.number).milestone,
        Some(beta),
        "not detached"
    );
    assert_eq!(
        w.problem().await.as_deref(),
        Some("the milestone `Refused` was not created: Memory refused create_milestone (422): Validation Failed")
    );

    w.rename(refused, "Allowed").await;
    w.round().await;
    let allowed = Some(w.hub_milestone("Allowed").number);
    assert_eq!(w.hub().issue(link.number).milestone, allowed);
    let filed = w.link_of(waiting).await.expect("it was published");
    assert_eq!(w.hub().issue(filed.number).milestone, allowed);
    assert_eq!(w.problem().await, None);
}

/// After a crash the link is made from what the hub holds.
#[tokio::test]
async fn an_adopted_issue_keeps_the_milestone_the_hub_has_it_in() {
    let w = two_way_world().await;
    let number = w.hub().file_milestone("Beta");
    let task = w.planned_task("Ours", "").await;
    w.hub().file_issue(8, "Ours", Some(&issue_text(&task)), BOT);
    w.hub().place_issue(8, Some(number));
    w.round().await;
    let link = w.link(8).await;
    assert_eq!(link.issue_id, task.id);
    assert_eq!(link.milestone_number, Some(number));
    assert_eq!(w.writes(), [""; 0], "it is where it should be");
}
