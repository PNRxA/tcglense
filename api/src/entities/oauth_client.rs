use sea_orm::entity::prelude::*;

/// SeaORM entity for the `oauth_clients` table: one dynamically registered (RFC 7591)
/// **public** OAuth client — no secret is ever issued.
///
/// `client_id_hash` is the SHA-256 hex of the issued `tcgc_<hex>` client id (the plaintext
/// is returned once, in the registration response, like every other opaque credential in
/// this codebase). `redirect_uris` is a JSON text array of the exact URI strings the client
/// registered; an authorization request must present one of them (exactly, or — for a
/// loopback URI — modulo the port). `client_name` is sanitised display text, shown on the
/// consent page; nothing else the client sent (logo, client URI, contacts) is stored.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "oauth_clients")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    #[sea_orm(unique)]
    pub client_id_hash: String,
    pub client_name: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub redirect_uris: String,
    pub created_at: DateTimeUtc,
    pub last_used_at: Option<DateTimeUtc>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
