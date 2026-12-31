//! How sure the decision model must be before Hulahoop acts on its reading,
//! on the connection that serves it. Null is "not set": the server's default
//! applies, so the default is written in the server alone.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table("connectors")
                    .add_column(ColumnDef::new("decision_bar").double())
                    .to_owned(),
            )
            .await
    }
}
