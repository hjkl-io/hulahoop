//! An issue Hulahoop's own login wrote that no task is linked to, as a crash
//! between writing it and storing its link leaves behind.

use super::world::{issue_text, quiet_world, sync_world, two_way_world, SyncWorld, STRANGER};
use crate::hub::tests::memory::BOT;
use crate::issue_sync::IssueSync;
use crate::model::Issue;
use crate::services::issues::TextField;
use crate::services::repos::NewRepo;
use crate::services::{IssueService, RepoService};
use crate::tasks::NewIssue;
use uuid::Uuid;

fn marker(task: Uuid) -> String {
    format!("Text\n\n---\nHulahoop task `WID-9`\n<!-- hulahoop-task: {task} -->")
}

/// A task of the world's workspace in no repository.
async fn task_nowhere(w: &SyncWorld) -> Uuid {
    let new = NewIssue {
        workspace_id: Some(w.workspace),
        title: "Nowhere".into(),
        ..NewIssue::default()
    };
    w.base.engine.create_issue(new).await.unwrap().id
}

/// A task of the world's project in another repository.
async fn task_elsewhere(w: &SyncWorld) -> Uuid {
    let project = w.base.task().await.project_id;
    let repo = RepoService::new(&w.base.engine.db)
        .create(NewRepo {
            project_id: project.unwrap(),
            name: "gadgets",
            remote_url: "memory://acme/gadgets",
            vcs: "jj",
            base_bookmark: "main",
        })
        .await
        .unwrap();
    let task = w.write_task("Elsewhere", "", None).await.id;
    IssueService::new(&w.base.engine.db)
        .move_to(task, project, Some(repo))
        .await
        .unwrap();
    task
}

/// Leaves the task's issue 8 on the hub as publishing writes it: with the
/// task's text and in its milestone, `Beta`.
fn file_as_published(w: &SyncWorld, task: &Issue) {
    let milestone = w.hub().file_milestone("Beta");
    w.hub()
        .file_issue(8, &task.title, Some(&issue_text(task)), BOT);
    w.hub().place_issue(8, Some(milestone));
}

#[tokio::test]
async fn the_bots_issue_is_linked_to_the_task_it_marks() {
    let w = two_way_world().await;
    let task = w.planned_task("It wobbles", "Badly.").await;
    file_as_published(&w, &task);
    w.round().await;
    w.round().await;
    let link = w.link(8).await;
    assert_eq!(link.issue_id, task.id);
    assert_eq!(link.created_by, "hulahoop");
    assert_eq!(link.author_login, BOT);
    assert!(!link.outside);
    assert_eq!(link.hub_updated_at, w.hub().issue(8).updated_at);
    assert_eq!(w.writes(), [""; 0], "the hub holds the text already");
    assert_eq!(w.titles().await, ["It wobbles"]);
}

#[tokio::test]
async fn an_edit_made_since_the_crash_is_sent_in_the_same_round() {
    let w = two_way_world().await;
    let task = w.planned_task("It wobbles", "Badly.").await;
    file_as_published(&w, &task);
    w.edit_task(task.id, TextField::Title, "It wobbles a lot")
        .await;
    w.round().await;
    assert_eq!(w.link(8).await.issue_id, task.id);
    assert_eq!(w.hub().issue(8).title, "It wobbles a lot");
    assert_eq!(w.writes(), ["change_issue"]);
}

/// The repository went back to Inbound, or the sync began after the crash.
#[tokio::test]
async fn adoption_needs_neither_two_way_nor_an_issue_filed_since_the_start() {
    let w = quiet_world().await;
    let task = w.planned_task("It wobbles", "Badly.").await;
    let text = issue_text(&task);
    w.hub().file_issue(8, "It wobbles", Some(&text), BOT);
    w.set(IssueSync::Inbound).await;
    w.hub().edit_issue(8, "It wobbles", Some(&text));
    w.round().await;
    assert_eq!(w.link(8).await.issue_id, task.id);
    assert_eq!(w.titles().await, ["It wobbles"]);
    assert_eq!(w.writes(), [""; 0]);
}

#[tokio::test]
async fn the_bots_issue_without_a_usable_marker_is_not_filed() {
    for mode in [IssueSync::TwoWay, IssueSync::Inbound] {
        let w = sync_world().await;
        w.set(mode).await;
        let nowhere = task_nowhere(&w).await;
        let elsewhere = task_elsewhere(&w).await;
        let before = w.titles().await;
        let broken = "<!-- hulahoop-task: WID-9 -->".to_string();
        let bodies = [
            None,
            Some("No marker.".to_string()),
            Some(broken),
            Some(marker(Uuid::now_v7())),
            Some(marker(nowhere)),
            Some(marker(elsewhere)),
        ];
        for (number, body) in (20..).zip(&bodies) {
            w.hub().file_issue(number, "Orphan", body.as_deref(), BOT);
        }
        w.round().await;
        assert_eq!(w.titles().await, before, "{mode:?}");
        for (number, body) in (20..).zip(&bodies) {
            assert_eq!(w.find_link(number).await, None, "{mode:?}: {body:?}");
        }
        assert_eq!(w.problem().await, None);
    }
}

#[tokio::test]
async fn a_task_that_has_its_issue_takes_no_second_one() {
    let w = two_way_world().await;
    let task = w.planned_task("It wobbles", "Badly.").await;
    w.round().await;
    let link = w.link_of(task.id).await.expect("it was published");
    w.hub()
        .file_issue(40, "It wobbles", Some(&issue_text(&task)), BOT);
    w.round().await;
    assert_eq!(w.find_link(40).await, None);
    assert_eq!(w.link_of(task.id).await, Some(link));
    assert_eq!(w.titles().await, ["It wobbles"]);
}

/// Anyone can paste a marker; only the login's own issues are believed.
#[tokio::test]
async fn a_strangers_issue_with_a_marker_is_a_task_of_its_own() {
    let w = two_way_world().await;
    let task = w.write_task("Ours", "", None).await;
    w.hub()
        .file_issue(8, "Pasted", Some(&issue_text(&task)), STRANGER);
    w.round().await;
    assert_eq!(w.link_of(task.id).await, None);
    assert_eq!(w.titles().await, ["Ours", "Pasted"]);
    assert_eq!(w.link(8).await.created_by, "hub");
}
