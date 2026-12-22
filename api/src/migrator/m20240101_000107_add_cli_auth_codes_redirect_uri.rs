use sea_orm_migration::prelude::*;

/// `cli_auth_codes.redirect_uri` — the packaged-app callback a sign-in code was authorized for
/// (`handlers::cli_auth`, `APP_AUTH_REDIRECT_URIS`). `NULL` for a CLI (loopback) code, which is
/// every existing row.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(CliAuthCodes::Table)
                    .add_column(ColumnDef::new(CliAuthCodes::RedirectUri).string().null())
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(CliAuthCodes::Table)
                    .drop_column(CliAuthCodes::RedirectUri)
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum CliAuthCodes {
    Table,
    RedirectUri,
}
