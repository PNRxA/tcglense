//! Dynamically registered public clients (RFC 7591): issue, look up, prune.
//!
//! A client id is an opaque `tcgc_<64 hex>` value stored only as its SHA-256 hex, like
//! every other credential here. It is not a secret for a public client — PKCE is what
//! protects the code — but hashing it costs nothing and keeps the table free of anything a
//! database read could replay.

use chrono::{Duration, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set,
    sea_query::{Expr, Query},
};

use crate::{
    auth::secret::{generate_secret, sha256_hex},
    entities::{oauth_client, oauth_grant, prelude::OauthClient},
    error::AppError,
};

/// The label prefixing every issued client id.
pub const CLIENT_ID_PREFIX: &str = "tcgc_";

/// Longest stored client name, in characters.
pub const MAX_CLIENT_NAME_CHARS: usize = 100;

/// A client with no grant left is pruned once it has been registered **and** idle (no
/// token exchange or refresh) this long. Generous on purpose: some clients (the MCP SDK's)
/// save their registration and reuse the `client_id` on every later connection, and one
/// that comes back with a pruned id is stuck on an error page until the user removes and
/// re-adds the connection — so the id should outlive any plausible gap between a first
/// abandoned attempt and a retry. The per-IP registration quota and body cap bound how
/// fast the table can grow meanwhile.
const UNUSED_CLIENT_TTL: Duration = Duration::days(30);

/// A freshly registered client: the plaintext id (returned once) and the stored row.
#[derive(Debug)]
pub struct RegisteredClient {
    pub client_id: String,
    pub model: oauth_client::Model,
}

/// Whether `c` is a Unicode bidirectional formatting control: the Arabic letter mark,
/// the LRM/RLM marks, the embeddings/overrides (U+202A–U+202E) and the isolates
/// (U+2066–U+2069). They are category Cf, so [`char::is_control`] (Cc only) misses them —
/// and an unterminated override in a name rendered inline would visually reorder the text
/// after it (the consent page's "name provided by the app, not verified" label).
fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Sanitise a client-supplied display name: drop control characters (Cc) and bidi
/// controls, trim, cap at [`MAX_CLIENT_NAME_CHARS`]; blank → `None`. It is rendered as
/// text on the consent page, never as markup, but there is no reason to store a bell
/// character either. Other invisible format characters (e.g. U+200B) are kept: they can't
/// reorder the surrounding text, and the name is labelled self-reported anyway.
pub fn sanitize_client_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !c.is_control() && !is_bidi_control(c))
        .collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.chars().take(MAX_CLIENT_NAME_CHARS).collect())
}

/// A stored client's display name as it may be shown: re-run through
/// [`sanitize_client_name`] on the way out, so a row registered before a sanitiser rule
/// existed is held to it too. Every read-back of a client name goes through here.
pub fn display_name(client: &oauth_client::Model) -> Option<String> {
    client.client_name.as_deref().and_then(sanitize_client_name)
}

/// Persist a new client with its (already validated) redirect URIs.
pub async fn register(
    db: &DatabaseConnection,
    client_name: Option<String>,
    redirect_uris: &[String],
) -> Result<RegisteredClient, AppError> {
    let client_id = format!("{CLIENT_ID_PREFIX}{}", generate_secret());
    let redirect_json = serde_json::to_string(redirect_uris)
        .map_err(|err| AppError::Internal(format!("serialise redirect uris: {err}")))?;
    let model = oauth_client::ActiveModel {
        client_id_hash: Set(sha256_hex(&client_id)),
        client_name: Set(client_name),
        redirect_uris: Set(redirect_json),
        created_at: Set(Utc::now()),
        last_used_at: Set(None),
        ..Default::default()
    }
    .insert(db)
    .await?;
    Ok(RegisteredClient { client_id, model })
}

/// Look a presented client id up. `None` for anything unknown (including a value that
/// isn't even `tcgc_`-shaped — no query is spent on it).
pub async fn find<C: sea_orm::ConnectionTrait>(
    db: &C,
    presented: &str,
) -> Result<Option<oauth_client::Model>, AppError> {
    if !presented.starts_with(CLIENT_ID_PREFIX) || presented.len() > 128 {
        return Ok(None);
    }
    Ok(OauthClient::find()
        .filter(oauth_client::Column::ClientIdHash.eq(sha256_hex(presented)))
        .one(db)
        .await?)
}

/// The client's registered redirect URIs. A corrupt row decodes to none — which matches
/// nothing, so the client simply can't be authorized.
pub fn redirect_uris(client: &oauth_client::Model) -> Vec<String> {
    serde_json::from_str(&client.redirect_uris).unwrap_or_default()
}

/// Best-effort `last_used_at` stamp on a successful token exchange or refresh.
pub async fn touch(db: &impl sea_orm::ConnectionTrait, client_id: i32) {
    let result = OauthClient::update_many()
        .col_expr(oauth_client::Column::LastUsedAt, Expr::value(Utc::now()))
        .filter(oauth_client::Column::Id.eq(client_id))
        .exec(db)
        .await;
    if let Err(err) = result {
        tracing::debug!(error = %err, "failed to stamp oauth_clients.last_used_at (non-fatal)");
    }
}

/// Delete clients that hold no grant at all and have been registered and unused for
/// [`UNUSED_CLIENT_TTL`]. Run **after** [`super::grants::prune_dead`]: a client whose every
/// grant has been dead long enough to be pruned then has none left and goes too.
///
/// What a client presenting a pruned id gets depends on where it presents it. At the token
/// endpoint it is `invalid_client`, which a client can act on (re-register). At the
/// authorization endpoint the RFC forbids redirecting to an unverified client, so the
/// browser shows the consent page's "unknown app" error, which tells the user to remove and
/// re-add the connection in their app — the client itself never hears about it. A client
/// that registers afresh on every new connection (claude.ai does) never meets either.
pub async fn prune_unused(db: &DatabaseConnection) -> Result<u64, AppError> {
    let cutoff = Utc::now() - UNUSED_CLIENT_TTL;
    let result = OauthClient::delete_many()
        .filter(oauth_client::Column::CreatedAt.lte(cutoff))
        .filter(
            oauth_client::Column::LastUsedAt
                .is_null()
                .or(oauth_client::Column::LastUsedAt.lte(cutoff)),
        )
        .filter(
            oauth_client::Column::Id.not_in_subquery(
                Query::select()
                    .column(oauth_grant::Column::ClientId)
                    .from(oauth_grant::Entity)
                    .to_owned(),
            ),
        )
        .exec(db)
        .await?;
    Ok(result.rows_affected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_names_are_sanitised() {
        assert_eq!(
            sanitize_client_name("  Claude\u{7}  "),
            Some("Claude".into())
        );
        assert_eq!(sanitize_client_name(" \n\t "), None);
        assert_eq!(
            sanitize_client_name(&"x".repeat(500)).map(|s| s.chars().count()),
            Some(MAX_CLIENT_NAME_CHARS)
        );
        assert_eq!(
            sanitize_client_name("Ch\u{200b}at GPT"),
            Some("Ch\u{200b}at GPT".into())
        );
    }

    #[test]
    fn client_names_lose_bidi_controls() {
        let all = "\u{061C}\u{200E}\u{200F}\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}\u{2069}";
        assert_eq!(sanitize_client_name(all), None);
        assert_eq!(sanitize_client_name(&format!(" {all} \t")), None);
        assert_eq!(
            sanitize_client_name("Cla\u{202E}ude\u{2066} App\u{200F}"),
            Some("Claude App".into())
        );
        assert_eq!(
            sanitize_client_name("\u{202E}Good \u{061C}Bot\u{2069}"),
            Some("Good Bot".into())
        );
    }

    #[test]
    fn display_name_re_sanitises_a_stored_name() {
        let model = oauth_client::Model {
            id: 1,
            client_id_hash: String::new(),
            client_name: Some("Evil\u{202E}App".into()),
            redirect_uris: "[]".into(),
            created_at: Utc::now(),
            last_used_at: None,
        };
        assert_eq!(display_name(&model), Some("EvilApp".into()));
        let blank = oauth_client::Model {
            client_name: Some("\u{202E}".into()),
            ..model
        };
        assert_eq!(display_name(&blank), None);
    }

    #[tokio::test]
    async fn register_then_find_by_the_plaintext_id_only() {
        let db = crate::test_support::migrated_memory_db().await;
        let uris = vec!["https://claude.ai/cb".to_string()];
        let issued = register(&db, Some("Claude".into()), &uris)
            .await
            .expect("register");
        assert!(issued.client_id.starts_with("tcgc_"));
        assert_ne!(issued.model.client_id_hash, issued.client_id);

        let found = find(&db, &issued.client_id)
            .await
            .expect("query")
            .expect("found");
        assert_eq!(found.id, issued.model.id);
        assert_eq!(redirect_uris(&found), uris);
        assert!(find(&db, "tcgc_nope").await.expect("query").is_none());
        assert!(
            find(&db, &issued.model.client_id_hash)
                .await
                .expect("query")
                .is_none(),
            "the stored hash is not itself a client id"
        );
    }
}
