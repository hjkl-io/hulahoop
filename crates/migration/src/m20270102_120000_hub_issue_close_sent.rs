//! When the close of a finished task's issue was sent to its hub, so that it
//! is sent once per finish.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table("hub_issues")
                    .add_column(ColumnDef::new("close_sent_at").text().null())
                    .to_owned(),
            )
            .await
    }
}
