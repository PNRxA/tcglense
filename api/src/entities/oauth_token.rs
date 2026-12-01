use sea_orm::entity::prelude::*;

/// SeaORM entity for the `oauth_tokens` table: an OAuth access (`tcgo_…`) or refresh
/// (`tcgr_…`) token, stored only as the SHA-256 hex of its plaintext.
///
/// `kind` is `access` or `refresh`. A refresh token is rotated on every use: the spend
/// stamps `consumed_at` (atomically), and presenting a spent one outside the short race
/// grace window revokes the whole grant. Liveness is always judged together with the
/// owning grant (`revoked_at IS NULL`).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "oauth_tokens")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub grant_id: i32,
    pub kind: String,
    #[sea_orm(unique)]
    pub token_hash: String,
    pub expires_at: DateTimeUtc,
    pub consumed_at: Option<DateTimeUtc>,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The grant the token was issued under — resolved in the same round-trip as the token
    /// so a revoked grant is rejected without a second query.
    #[sea_orm(
        belongs_to = "super::oauth_grant::Entity",
        from = "Column::GrantId",
        to = "super::oauth_grant::Column::Id"
    )]
    OauthGrant,
}

impl Related<super::oauth_grant::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::OauthGrant.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
