//! How a repository's issues on its hub and Hulahoop's tasks follow each
//! other. `off` until an owner turns it on.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table("repos")
                    .add_column(
                        ColumnDef::new("issue_sync")
                            .text()
                            .not_null()
                            .default("off"),
                    )
                    .to_owned(),
            )
            .await
    }
}
