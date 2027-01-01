use super::*;
use crate::services::testing::TestDb;
use crate::services::tests::rows::{comment, repository, task};
use std::collections::HashSet;

fn map(comment_id: Uuid, issue_id: Uuid, repo_id: Uuid) -> NewCommentMap<'static> {
    NewCommentMap {
        comment_id,
        issue_id,
        repo_id,
        hub_ref: "github-812",
        created_by: "hub",
        author_login: "octocat",
        outside: true,
    }
}

#[tokio::test]
async fn a_mapped_comment_is_known_by_its_ref_in_its_repository() {
    let (db, workspace) = TestDb::new("hub-comments-known").await;
    let repo = repository(&db, workspace).await;
    let other_repo = repository(&db, workspace).await;
    let issue = task(&db, workspace, repo, 1).await;
    let mapped = comment(&db, issue, "hub", "octocat").await;
    let plain = comment(&db, issue, "hub", "octocat").await;
    HubIssueCommentService::map_in(&db.orm, map(mapped, issue, repo))
        .await
        .unwrap();

    let comments = HubIssueCommentService::new(&db);
    assert!(comments.known(repo, "github-812").await.unwrap());
    assert!(!comments.known(repo, "github-813").await.unwrap());
    assert!(!comments.known(other_repo, "github-812").await.unwrap());

    let maps = comments.of_comments(&[mapped, plain]).await.unwrap();
    assert_eq!(
        maps.keys().copied().collect::<HashSet<_>>(),
        HashSet::from([mapped])
    );
    let read = &maps[&mapped];
    assert_eq!(
        (read.comment_id, read.issue_id, read.repo_id),
        (mapped, issue, repo)
    );
    assert_eq!(read.hub_ref, "github-812");
    assert_eq!(
        (read.created_by.as_str(), read.author_login.as_str()),
        ("hub", "octocat")
    );
    assert!(read.outside);
    assert!(!read.created_at.is_empty());
}

#[tokio::test]
async fn one_hub_comment_is_one_comment() {
    let (db, workspace) = TestDb::new("hub-comments-unique").await;
    let repo = repository(&db, workspace).await;
    let other_repo = repository(&db, workspace).await;
    let issue = task(&db, workspace, repo, 1).await;
    let first = comment(&db, issue, "hub", "octocat").await;
    let second = comment(&db, issue, "hub", "octocat").await;
    HubIssueCommentService::map_in(&db.orm, map(first, issue, repo))
        .await
        .unwrap();

    let refused = HubIssueCommentService::map_in(&db.orm, map(second, issue, repo))
        .await
        .unwrap_err();
    let said = format!("{refused:#}");
    assert!(
        said.contains(
            "UNIQUE constraint failed: hub_issue_comments.repo_id, hub_issue_comments.hub_ref"
        ),
        "{said}"
    );
    HubIssueCommentService::map_in(&db.orm, map(second, issue, other_repo))
        .await
        .expect("the same ref in another repository is another comment");
}
