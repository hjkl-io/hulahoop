//! `repos.hub`: which kind of hub holds a repository.

use super::*;

#[tokio::test]
async fn a_new_repository_is_on_github() {
    let (db, project) = project().await;
    assert_eq!(attach(&db, project, "app").await.hub, "github");
}

#[tokio::test]
async fn the_hub_is_read_from_the_row() {
    let (db, project) = project().await;
    let repo = attach(&db, project, "app").await;
    sqlx::query("update repos set hub = 'elsewhere' where id = ?")
        .bind(repo.id)
        .execute(&db.pool)
        .await
        .unwrap();
    let read = RepoService::new(&db).get(repo.id).await.unwrap();
    assert_eq!(read.hub, "elsewhere");
}

#[tokio::test]
async fn the_column_is_text_never_null_and_defaults_to_github() {
    let (db, _) = project().await;
    let column: (String, bool, Option<String>) = sqlx::query_as(
        "select lower(type), \"notnull\", dflt_value from pragma_table_info('repos') where name = 'hub'",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(column, ("text".into(), true, Some("'github'".into())));
}
