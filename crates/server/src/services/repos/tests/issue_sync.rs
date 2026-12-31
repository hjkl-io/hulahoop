//! `repos.issue_sync`: how a repository's issues follow Hulahoop's tasks.

use super::*;

#[tokio::test]
async fn the_column_is_text_never_null_and_defaults_to_off() {
    let (db, _) = project().await;
    let column: (String, bool, Option<String>) = sqlx::query_as(
        "select lower(type), \"notnull\", dflt_value from pragma_table_info('repos') where name = 'issue_sync'",
    )
    .fetch_one(&db.pool)
    .await
    .expect("repos.issue_sync exists");
    assert_eq!(column, ("text".into(), true, Some("'off'".into())));
}

#[tokio::test]
async fn only_a_repository_that_is_not_off_is_syncing() {
    let (db, project) = project().await;
    let repos = RepoService::new(&db);
    let off = attach(&db, project, "off").await;
    let inbound = attach(&db, project, "inbound").await;
    assert!(repos.syncing().await.unwrap().is_empty());
    repos
        .set_issue_sync(inbound.id, IssueSync::Inbound)
        .await
        .unwrap();
    let syncing: Vec<Uuid> = repos
        .syncing()
        .await
        .unwrap()
        .iter()
        .map(|repo| repo.id)
        .collect();
    assert_eq!(syncing, [inbound.id]);
    assert_eq!(repos.issue_sync(off.id).await.unwrap(), IssueSync::Off);
}
