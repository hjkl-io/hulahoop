//! Which kind of hub holds a repository. Every repository there is so far is
//! on GitHub, so that is the default.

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
                    .add_column(ColumnDef::new("hub").text().not_null().default("github"))
                    .to_owned(),
            )
            .await
    }
}
