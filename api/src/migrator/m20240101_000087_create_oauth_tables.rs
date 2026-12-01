//! The OAuth 2.1 authorization server's four tables (see [`crate::oauth`]): dynamically
//! registered public clients, one grant per user approval, single-use authorization codes,
//! and the access/refresh tokens a grant issues. Every credential column holds only the
//! SHA-256 hex of an opaque random value; the plaintext never touches the database.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // ---- oauth_clients: one dynamically registered (RFC 7591) public client ----
        manager
            .create_table(
                Table::create()
                    .table(OauthClients::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(OauthClients::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    // SHA-256 hex of the issued `tcgc_…` client id (the lookup key).
                    .col(
                        ColumnDef::new(OauthClients::ClientIdHash)
                            .string()
                            .not_null(),
                    )
                    .col(ColumnDef::new(OauthClients::ClientName).string().null())
                    // JSON text array of the exact redirect URI strings registered.
                    .col(ColumnDef::new(OauthClients::RedirectUris).text().not_null())
                    .col(
                        ColumnDef::new(OauthClients::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(OauthClients::LastUsedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_oauth_clients_client_id_hash")
                    .table(OauthClients::Table)
                    .col(OauthClients::ClientIdHash)
                    .unique()
                    .to_owned(),
            )
            .await?;
        // The maintenance prune deletes never-used clients by registration age.
        manager
            .create_index(
                Index::create()
                    .name("idx_oauth_clients_created_at")
                    .table(OauthClients::Table)
                    .col(OauthClients::CreatedAt)
                    .to_owned(),
            )
            .await?;

        // ---- oauth_grants: one row per user approval of one client ----
        manager
            .create_table(
                Table::create()
                    .table(OauthGrants::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(OauthGrants::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(OauthGrants::UserId).integer().not_null())
                    .col(ColumnDef::new(OauthGrants::ClientId).integer().not_null())
                    // `read` or `read write` (the OAuth spelling).
                    .col(ColumnDef::new(OauthGrants::Scope).string().not_null())
                    .col(ColumnDef::new(OauthGrants::Resource).string().not_null())
                    // `host[:port]` of the redirect URI the approving code was actually
                    // delivered to (stamped at the code exchange) — what the user's
                    // connected-apps list shows, so it can never disagree with the host the
                    // consent page displayed.
                    .col(
                        ColumnDef::new(OauthGrants::RedirectHost)
                            .string()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(OauthGrants::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(OauthGrants::LastUsedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(OauthGrants::RevokedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_oauth_grants_user_id")
                            .from(OauthGrants::Table, OauthGrants::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_oauth_grants_client_id")
                            .from(OauthGrants::Table, OauthGrants::ClientId)
                            .to(OauthClients::Table, OauthClients::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        // The management list + the password-reset sweep are per user.
        manager
            .create_index(
                Index::create()
                    .name("idx_oauth_grants_user_id")
                    .table(OauthGrants::Table)
                    .col(OauthGrants::UserId)
                    .to_owned(),
            )
            .await?;
        // The FK cascade and the "client has no grants left" prune are per client.
        manager
            .create_index(
                Index::create()
                    .name("idx_oauth_grants_client_id")
                    .table(OauthGrants::Table)
                    .col(OauthGrants::ClientId)
                    .to_owned(),
            )
            .await?;

        // ---- oauth_codes: single-use, PKCE-bound authorization codes ----
        manager
            .create_table(
                Table::create()
                    .table(OauthCodes::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(OauthCodes::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(OauthCodes::CodeHash).string().not_null())
                    .col(ColumnDef::new(OauthCodes::UserId).integer().not_null())
                    .col(ColumnDef::new(OauthCodes::ClientId).integer().not_null())
                    // The exact redirect_uri string the authorization request presented.
                    .col(ColumnDef::new(OauthCodes::RedirectUri).text().not_null())
                    .col(
                        ColumnDef::new(OauthCodes::CodeChallenge)
                            .string()
                            .not_null(),
                    )
                    .col(ColumnDef::new(OauthCodes::Scope).string().not_null())
                    .col(ColumnDef::new(OauthCodes::Resource).string().not_null())
                    // The approving user's `session_version` when the code was minted (the
                    // `cli_auth_codes` idiom): the exchange refuses the code once a password
                    // reset has moved it on.
                    .col(
                        ColumnDef::new(OauthCodes::SessionVersion)
                            .big_integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(OauthCodes::ExpiresAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(OauthCodes::ConsumedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    // The grant this code's exchange created — so a replay can revoke it.
                    // FK-less on purpose: a pruned grant must not take the code's replay
                    // record with it (and a dangling id simply revokes nothing).
                    .col(ColumnDef::new(OauthCodes::GrantId).integer().null())
                    .col(
                        ColumnDef::new(OauthCodes::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_oauth_codes_user_id")
                            .from(OauthCodes::Table, OauthCodes::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_oauth_codes_client_id")
                            .from(OauthCodes::Table, OauthCodes::ClientId)
                            .to(OauthClients::Table, OauthClients::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_oauth_codes_code_hash")
                    .table(OauthCodes::Table)
                    .col(OauthCodes::CodeHash)
                    .unique()
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_oauth_codes_user_id")
                    .table(OauthCodes::Table)
                    .col(OauthCodes::UserId)
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_oauth_codes_client_id")
                    .table(OauthCodes::Table)
                    .col(OauthCodes::ClientId)
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_oauth_codes_expires_at")
                    .table(OauthCodes::Table)
                    .col(OauthCodes::ExpiresAt)
                    .to_owned(),
            )
            .await?;

        // ---- oauth_tokens: access + refresh tokens a grant issued ----
        manager
            .create_table(
                Table::create()
                    .table(OauthTokens::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(OauthTokens::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(OauthTokens::GrantId).integer().not_null())
                    // `access` or `refresh`.
                    .col(ColumnDef::new(OauthTokens::Kind).string().not_null())
                    .col(ColumnDef::new(OauthTokens::TokenHash).string().not_null())
                    .col(
                        ColumnDef::new(OauthTokens::ExpiresAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    // Refresh rotation: stamped when the token is spent.
                    .col(
                        ColumnDef::new(OauthTokens::ConsumedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(OauthTokens::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_oauth_tokens_grant_id")
                            .from(OauthTokens::Table, OauthTokens::GrantId)
                            .to(OauthGrants::Table, OauthGrants::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_oauth_tokens_token_hash")
                    .table(OauthTokens::Table)
                    .col(OauthTokens::TokenHash)
                    .unique()
                    .to_owned(),
            )
            .await?;
        // The FK cascade, the live-grant check and the dead-grant prune are per grant.
        manager
            .create_index(
                Index::create()
                    .name("idx_oauth_tokens_grant_id")
                    .table(OauthTokens::Table)
                    .col(OauthTokens::GrantId)
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_oauth_tokens_expires_at")
                    .table(OauthTokens::Table)
                    .col(OauthTokens::ExpiresAt)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in [
            OauthTokens::Table.into_iden(),
            OauthCodes::Table.into_iden(),
            OauthGrants::Table.into_iden(),
            OauthClients::Table.into_iden(),
        ] {
            manager
                .drop_table(Table::drop().table(table).if_exists().to_owned())
                .await?;
        }
        Ok(())
    }
}

#[derive(DeriveIden)]
enum OauthClients {
    Table,
    Id,
    ClientIdHash,
    ClientName,
    RedirectUris,
    CreatedAt,
    LastUsedAt,
}

#[derive(DeriveIden)]
enum OauthGrants {
    Table,
    Id,
    UserId,
    ClientId,
    Scope,
    Resource,
    RedirectHost,
    CreatedAt,
    LastUsedAt,
    RevokedAt,
}

#[derive(DeriveIden)]
enum OauthCodes {
    Table,
    Id,
    CodeHash,
    UserId,
    ClientId,
    RedirectUri,
    CodeChallenge,
    Scope,
    Resource,
    SessionVersion,
    ExpiresAt,
    ConsumedAt,
    GrantId,
    CreatedAt,
}

#[derive(DeriveIden)]
enum OauthTokens {
    Table,
    Id,
    GrantId,
    Kind,
    TokenHash,
    ExpiresAt,
    ConsumedAt,
    CreatedAt,
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}
