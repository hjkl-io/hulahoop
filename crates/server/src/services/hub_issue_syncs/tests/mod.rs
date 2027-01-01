use super::*;
use crate::services::testing::TestDb;
use crate::services::tests::rows::repository;

const STARTED: &str = "2027-01-01T08:00:00Z";
const FIRST_POLL: &str = "2027-01-01T08:01:00Z";
const NEXT_POLL: &str = "2027-01-01T08:02:00Z";
const LAST_POLL: &str = "2027-01-01T08:03:00Z";

/// A repository whose sync began at `STARTED`.
async fn begun(tag: &str) -> (TestDb, Uuid) {
    let (db, workspace) = TestDb::new(tag).await;
    let repo = repository(&db, workspace).await;
    let syncs = HubIssueSyncService::new(&db);
    assert!(syncs.get(repo).await.unwrap().is_none());
    syncs.begin(repo, STARTED).await.unwrap();
    (db, repo)
}

async fn stored(db: &Db, repo: Uuid) -> HubIssueSync {
    HubIssueSyncService::new(db)
        .get(repo)
        .await
        .unwrap()
        .expect("the sync has begun")
}

#[tokio::test]
async fn beginning_again_keeps_the_row_there_is() {
    let (db, repo) = begun("hub-syncs-begin").await;
    let syncs = HubIssueSyncService::new(&db);
    let row = stored(&db, repo).await;
    assert_eq!((row.repo_id, row.started_at.as_str()), (repo, STARTED));
    assert_eq!(
        (row.issues_seen_until, row.comments_seen_until),
        (None, None)
    );
    assert_eq!((row.problem, row.synced_at), (None, None));

    assert!(syncs
        .advance(repo, Some("i1"), None, FIRST_POLL)
        .await
        .unwrap());
    syncs.begin(repo, NEXT_POLL).await.unwrap();
    let row = stored(&db, repo).await;
    assert_eq!(row.started_at, STARTED);
    assert_eq!(row.issues_seen_until.as_deref(), Some("i1"));
    assert_eq!(row.synced_at.as_deref(), Some(FIRST_POLL));
}

#[tokio::test]
async fn a_poll_that_moves_no_cursor_writes_nothing() {
    let (db, repo) = begun("hub-syncs-advance").await;
    let syncs = HubIssueSyncService::new(&db);
    assert!(syncs
        .advance(repo, Some("i1"), Some("c1"), FIRST_POLL)
        .await
        .unwrap());

    for (issues, comments) in [
        (Some("i1"), Some("c1")),
        (Some("i1"), None),
        (None, Some("c1")),
        (None, None),
    ] {
        assert!(!syncs
            .advance(repo, issues, comments, NEXT_POLL)
            .await
            .unwrap());
        let row = stored(&db, repo).await;
        assert_eq!(row.issues_seen_until.as_deref(), Some("i1"));
        assert_eq!(row.comments_seen_until.as_deref(), Some("c1"));
        assert_eq!(row.synced_at.as_deref(), Some(FIRST_POLL));
    }

    assert!(syncs
        .advance(repo, Some("i1"), Some("c2"), LAST_POLL)
        .await
        .unwrap());
    let row = stored(&db, repo).await;
    assert_eq!(row.issues_seen_until.as_deref(), Some("i1"));
    assert_eq!(row.comments_seen_until.as_deref(), Some("c2"));
    assert_eq!(row.synced_at.as_deref(), Some(LAST_POLL));
}

#[tokio::test]
async fn a_problem_is_written_only_when_it_changes() {
    let (db, repo) = begun("hub-syncs-problem").await;
    let syncs = HubIssueSyncService::new(&db);
    for (problem, writes) in [
        (None, false),
        (Some("GitHub said 403."), true),
        (Some("GitHub said 403."), false),
        (Some("GitHub said 404."), true),
        (None, true),
        (None, false),
    ] {
        assert_eq!(
            syncs.set_problem(repo, problem).await.unwrap(),
            writes,
            "{problem:?}"
        );
        assert_eq!(stored(&db, repo).await.problem.as_deref(), problem);
    }
}
