use sea_orm::entity::prelude::*;

/// SeaORM entity for the `oauth_grants` table: one user's approval of one OAuth client.
///
/// Every token the approval leads to hangs off the grant (`oauth_tokens.grant_id`), so
/// revoking the grant (`revoked_at`) kills every access and refresh token it issued in one
/// stamp. `scope` is the OAuth spelling (`read` / `read write`); `resource` is the canonical
/// protected-resource URL the tokens are audience-bound to; `redirect_host` is the
/// `host[:port]` the approving code was delivered to. `last_used_at` is a throttled,
/// best-effort record of the most recent access-token authentication.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "oauth_grants")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub user_id: i32,
    /// `oauth_clients.id` (the row id, not the public `tcgc_` client id).
    pub client_id: i32,
    pub scope: String,
    pub resource: String,
    /// `host[:port]` of the redirect URI the approving code was delivered to.
    pub redirect_host: String,
    pub created_at: DateTimeUtc,
    pub last_used_at: Option<DateTimeUtc>,
    pub revoked_at: Option<DateTimeUtc>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The approved client — the management list shows its name and redirect host.
    #[sea_orm(
        belongs_to = "super::oauth_client::Entity",
        from = "Column::ClientId",
        to = "super::oauth_client::Column::Id"
    )]
    OauthClient,
}

impl Related<super::oauth_client::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::OauthClient.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
