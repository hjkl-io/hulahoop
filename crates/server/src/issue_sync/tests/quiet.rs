//! A round that finds nothing new writes nothing: every write is announced to
//! the apps that listen, which then load everything again.

use super::world::{sync_world, STRANGER};

#[tokio::test]
async fn a_quiet_round_writes_no_row() {
    let w = sync_world().await;
    let changes = &w.base.engine.db.changes;
    w.hub().file_issue(8, "It wobbles", None, STRANGER);
    w.hub().file_issue(9, "It squeaks", None, STRANGER);
    w.hub().comment_on_issue(8, "Mine too.", STRANGER);
    w.round().await;
    let (link, sync) = (w.link(8).await, w.sync().await);
    let task = w.task(link.issue_id).await;
    assert!(sync.issues_seen_until.is_some());
    assert!(sync.comments_seen_until.is_some());
    assert!(sync.synced_at.is_some());

    changes.settled().await;
    let mut events = changes.subscribe();
    let asked = w.hub().calls().len();
    w.round().await;
    assert!(w.hub().calls().len() > asked, "the round did ask the hub");
    changes.settled().await;
    let mut written = Vec::new();
    while let Ok(change) = events.try_recv() {
        written.extend(change.tables.clone());
    }
    assert!(written.is_empty(), "{written:?}");

    assert_eq!(w.link(8).await, link);
    assert_eq!(w.sync().await, sync);
    assert_eq!(w.task(task.id).await.updated_at, task.updated_at);
}
