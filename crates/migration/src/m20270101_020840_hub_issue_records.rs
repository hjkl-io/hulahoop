//! The records that tie tasks to the issues on a repository's hub: which task
//! is which issue, which comment is which hub comment, and what the poll of a
//! repository last saw. A row goes with its task, comment or repository.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

fn cascade(
    from: &'static str,
    column: &'static str,
    table: &'static str,
) -> ForeignKeyCreateStatement {
    ForeignKey::create()
        .from_tbl(from)
        .from_col(column)
        .to_tbl(table)
        .to_col("id")
        .on_delete(ForeignKeyAction::Cascade)
        .to_owned()
}

/// `accepted_by` has no foreign key: removing a person does not undo what
/// they accepted.
fn hub_issues() -> TableCreateStatement {
    Table::create()
        .table("hub_issues")
        .col(ColumnDef::new("issue_id").uuid().not_null().primary_key())
        .col(ColumnDef::new("repo_id").uuid().not_null())
        .col(ColumnDef::new("number").big_integer().not_null())
        .col(ColumnDef::new("url").text().not_null())
        .col(ColumnDef::new("created_by").text().not_null())
        .col(ColumnDef::new("author_login").text().not_null())
        .col(
            ColumnDef::new("outside")
                .big_integer()
                .not_null()
                .default(0),
        )
        .col(ColumnDef::new("accepted_at").text().null())
        .col(ColumnDef::new("accepted_by").uuid().null())
        .col(ColumnDef::new("state").text().not_null())
        .col(ColumnDef::new("text_seen").text().not_null())
        .col(ColumnDef::new("hub_updated_at").text().null())
        .col(ColumnDef::new("created_at").text().not_null())
        .foreign_key(&mut cascade("hub_issues", "issue_id", "issues"))
        .foreign_key(&mut cascade("hub_issues", "repo_id", "repos"))
        .to_owned()
}

fn hub_issue_comments() -> TableCreateStatement {
    Table::create()
        .table("hub_issue_comments")
        .col(ColumnDef::new("comment_id").uuid().not_null().primary_key())
        .col(ColumnDef::new("issue_id").uuid().not_null())
        .col(ColumnDef::new("repo_id").uuid().not_null())
        .col(ColumnDef::new("hub_ref").text().not_null())
        .col(ColumnDef::new("created_by").text().not_null())
        .col(ColumnDef::new("author_login").text().not_null())
        .col(
            ColumnDef::new("outside")
                .big_integer()
                .not_null()
                .default(0),
        )
        .col(ColumnDef::new("created_at").text().not_null())
        .foreign_key(&mut cascade("hub_issue_comments", "comment_id", "comments"))
        .foreign_key(&mut cascade("hub_issue_comments", "issue_id", "issues"))
        .foreign_key(&mut cascade("hub_issue_comments", "repo_id", "repos"))
        .to_owned()
}

fn hub_issue_syncs() -> TableCreateStatement {
    Table::create()
        .table("hub_issue_syncs")
        .col(ColumnDef::new("repo_id").uuid().not_null().primary_key())
        .col(ColumnDef::new("started_at").text().not_null())
        .col(ColumnDef::new("issues_seen_until").text().null())
        .col(ColumnDef::new("comments_seen_until").text().null())
        .col(ColumnDef::new("problem").text().null())
        .col(ColumnDef::new("synced_at").text().null())
        .foreign_key(&mut cascade("hub_issue_syncs", "repo_id", "repos"))
        .to_owned()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.create_table(hub_issues()).await?;
        manager
            .create_index(
                Index::create()
                    .name("hub_issues_number")
                    .table("hub_issues")
                    .col("repo_id")
                    .col("number")
                    .unique()
                    .to_owned(),
            )
            .await?;
        manager.create_table(hub_issue_comments()).await?;
        manager
            .create_index(
                Index::create()
                    .name("hub_issue_comments_ref")
                    .table("hub_issue_comments")
                    .col("repo_id")
                    .col("hub_ref")
                    .unique()
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("hub_issue_comments_issue")
                    .table("hub_issue_comments")
                    .col("issue_id")
                    .to_owned(),
            )
            .await?;
        manager.create_table(hub_issue_syncs()).await
    }
}
