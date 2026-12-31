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
