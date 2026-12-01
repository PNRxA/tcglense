use sea_orm::entity::prelude::*;

/// SeaORM entity for the `oauth_codes` table: a single-use, PKCE-bound OAuth authorization
/// code.
///
/// `code_hash` is the SHA-256 hex of the plaintext code (which only ever rides the redirect
/// back to the client). The code is bound to the approving user, the client, the **exact**
/// `redirect_uri` string the authorization request presented, the S256 `code_challenge`,
/// the granted `scope`, the `resource` and the user's `session_version` at issue. It is
/// spent by an atomic conditional update of `consumed_at`; `grant_id` records the grant the
/// exchange created, so a replay of a spent code can revoke it (OAuth 2.1 §4.1.3).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "oauth_codes")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    #[sea_orm(unique)]
    pub code_hash: String,
    pub user_id: i32,
    /// `oauth_clients.id`.
    pub client_id: i32,
    #[sea_orm(column_type = "Text")]
    pub redirect_uri: String,
    pub code_challenge: String,
    pub scope: String,
    pub resource: String,
    /// The approving user's `session_version` at issue; a password reset that moves it on
    /// makes the code unexchangeable.
    pub session_version: i64,
    pub expires_at: DateTimeUtc,
    pub consumed_at: Option<DateTimeUtc>,
    pub grant_id: Option<i32>,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
