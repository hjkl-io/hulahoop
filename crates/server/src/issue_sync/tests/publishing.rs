//! Which tasks become issues on a Two-way repository's hub, and that each
//! becomes one.

use super::world::{issue_text, quiet_world, two_way_world, SyncWorld};
use crate::db::now_rfc3339;
use crate::hub::tests::memory::BOT;
use crate::issue_sync::IssueSync;
use crate::services::issues::TextField;
use crate::services::repos::NewRepo;
use crate::services::{IssueService, RepoService};
use crate::tasks::NewIssue;

/// Most new issues a repository gets in one round.
const PER_ROUND: usize = 30;

/// The world's own task has no milestone, so only the test's tasks wait.
async fn creates(w: &SyncWorld) -> usize {
    w.round().await;
    let writes = w.writes();
    writes
        .iter()
        .filter(|write| **write == "create_issue")
        .count()
}

#[tokio::test]
async fn a_task_given_a_milestone_becomes_one_issue() {
    let w = two_way_world().await;
    let task = w.write_task("It wobbles", "Badly.", None).await;
    w.round().await;
    assert_eq!(w.writes(), [""; 0], "it has no milestone yet");

    let milestone = w.milestone().await;
    IssueService::new(&w.base.engine.db)
        .set_milestone(task.id, Some(milestone))
        .await
        .unwrap();
    w.round().await;
    let link = w.link_of(task.id).await.expect("it was published");
    let issue = w.hub().issue(link.number);
    assert_eq!(issue.title, "It wobbles");
    assert_eq!(issue.body, Some(issue_text(&task)));
    let held = w.hub().hub_milestones();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].title, "Beta");
    assert_eq!(issue.milestone, Some(held[0].number));
    assert_eq!(link.milestone_number, Some(held[0].number));
    assert_eq!(link.repo_id, w.base.repo);
    assert_eq!(link.url, issue.url);
    assert_eq!(link.created_by, "hulahoop");
    assert_eq!(link.author_login, BOT);
    assert!(!link.outside);
    assert_eq!(link.state, "open");
    assert_eq!(link.hub_updated_at, issue.updated_at);

    w.round().await;
    assert_eq!(w.writes(), ["create_issue"]);
    assert_eq!(w.link_of(task.id).await, Some(link));
    assert_eq!(w.problem().await, None);
}

#[tokio::test]
async fn a_round_with_nothing_to_send_writes_no_row() {
    let w = two_way_world().await;
    let task = w.planned_task("It wobbles", "Badly.").await;
    w.round().await;
    // This one moves the read cursor past the issue just written.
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
    assert_eq!(w.writes(), ["create_issue"]);
    assert!(w.link_of(task.id).await.is_some());
}

#[tokio::test]
async fn tasks_that_are_not_planned_work_of_the_repository_are_not_pushed() {
    let w = two_way_world().await;
    let engine = &w.base.engine;
    let issues = IssueService::new(&engine.db);
    let now = now_rfc3339();
    let bare = w.write_task("No milestone", "", None).await.id;
    let nowhere = engine
        .create_issue(NewIssue {
            workspace_id: Some(w.workspace),
            title: "No repository".into(),
            milestone_id: Some(w.milestone().await),
            ..NewIssue::default()
        })
        .await
        .unwrap();
    assert_eq!(nowhere.repo_id, None);
    let mut left_out = vec![bare, nowhere.id];
    for status in ["done", "cancelled"] {
        let task = w.planned_task(status, "").await.id;
        issues.set_status(task, status, None, &now).await.unwrap();
        left_out.push(task);
    }
    // Merged, and reopened since.
    let merged = w.planned_task("Merged", "").await.id;
    issues.finish(merged, None, &now).await.unwrap();
    issues.set_status(merged, "todo", None, &now).await.unwrap();
    assert!(w.task(merged).await.merged_at.is_some());
    left_out.push(merged);
    let wanted = w.planned_task("Wanted", "").await.id;

    w.round().await;
    for task in left_out {
        let title = w.task(task).await.title;
        assert_eq!(w.link_of(task).await, None, "{title}");
    }
    assert!(w.link_of(wanted).await.is_some());
    assert_eq!(w.writes(), ["create_issue"]);
}

#[tokio::test]
async fn nothing_is_pushed_on_inbound_or_off() {
    for mode in [IssueSync::Inbound, IssueSync::Off] {
        let w = quiet_world().await;
        w.set(mode).await;
        w.planned_task("Before", "").await;
        w.round().await;
        assert_eq!(w.writes(), [""; 0], "{mode:?}, never on Two-way");

        w.set(IssueSync::TwoWay).await;
        assert_eq!(creates(&w).await, 1);
        let before = w.tasks().await.remove(0);
        w.set(mode).await;
        let after = w.planned_task("After", "").await;
        w.edit_task(before.id, TextField::Title, "Edited").await;
        w.round().await;
        assert_eq!(w.writes(), ["create_issue"], "{mode:?}, after Two-way");
        assert!(w.link_of(after.id).await.is_none());

        w.set(IssueSync::TwoWay).await;
        w.round().await;
        assert!(w.link_of(after.id).await.is_some(), "it waited");
        let link = w.link_of(before.id).await.unwrap();
        assert_eq!(w.hub().issue(link.number).title, "Edited");
    }
}

#[tokio::test]
async fn a_round_publishes_the_thirty_oldest_and_the_next_one_the_rest() {
    let w = two_way_world().await;
    let milestone = w.milestone().await;
    let mut tasks = Vec::new();
    for at in 0..PER_ROUND + 2 {
        let title = format!("Task {at}");
        tasks.push(w.write_task(&title, "", Some(milestone)).await.id);
    }
    assert_eq!(creates(&w).await, PER_ROUND);
    for (at, task) in tasks.iter().enumerate() {
        let published = w.link_of(*task).await.is_some();
        assert_eq!(published, at < PER_ROUND, "task {at}");
    }
    assert_eq!(creates(&w).await, PER_ROUND + 2);
    assert!(w.link_of(tasks[PER_ROUND + 1]).await.is_some());
    assert_eq!(creates(&w).await, PER_ROUND + 2);
}

#[tokio::test]
async fn two_way_is_refused_without_a_remote_on_a_hub() {
    let w = quiet_world().await;
    let local = RepoService::new(&w.base.engine.db)
        .create(NewRepo {
            project_id: w.base.task().await.project_id.unwrap(),
            name: "gadgets",
            remote_url: "/srv/gadgets",
            vcs: "jj",
            base_bookmark: "main",
        })
        .await
        .unwrap();
    let user = w.user().await;
    let refused = w
        .base
        .engine
        .set_issue_sync(user, local, IssueSync::TwoWay)
        .await;
    assert_eq!(
        refused.unwrap_err().to_string(),
        "`gadgets` has no remote on a code hub, so it has no issues to sync."
    );
    w.set(IssueSync::TwoWay).await;
    assert!(w.find_sync().await.is_some(), "Two-way begins the sync");
}
