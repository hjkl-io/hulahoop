//! The milestone a linked issue was last attached to on its hub, and which hub
//! milestone each milestone is in a repository. A row goes with its milestone
//! or repository.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

fn cascade(column: &'static str, table: &'static str) -> ForeignKeyCreateStatement {
    ForeignKey::create()
        .from_tbl("hub_milestones")
        .from_col(column)
        .to_tbl(table)
        .to_col("id")
        .on_delete(ForeignKeyAction::Cascade)
        .to_owned()
}

fn hub_milestones() -> TableCreateStatement {
    Table::create()
        .table("hub_milestones")
        .col(ColumnDef::new("milestone_id").uuid().not_null())
        .col(ColumnDef::new("repo_id").uuid().not_null())
        .col(ColumnDef::new("number").big_integer().not_null())
        .col(ColumnDef::new("url").text().not_null())
        .col(ColumnDef::new("title").text().not_null())
        .col(ColumnDef::new("created_at").text().not_null())
        .primary_key(Index::create().col("milestone_id").col("repo_id"))
        .foreign_key(&mut cascade("milestone_id", "milestones"))
        .foreign_key(&mut cascade("repo_id", "repos"))
        .to_owned()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table("hub_issues")
                    .add_column(ColumnDef::new("milestone_number").big_integer().null())
                    .to_owned(),
            )
            .await?;
        manager.create_table(hub_milestones()).await?;
        manager
            .create_index(
                Index::create()
                    .name("hub_milestones_number")
                    .table("hub_milestones")
                    .col("repo_id")
                    .col("number")
                    .unique()
                    .to_owned(),
            )
            .await
    }
}
