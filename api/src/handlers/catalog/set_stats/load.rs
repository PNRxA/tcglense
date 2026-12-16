//! The one read behind the set stats: the set's printings — [`set_grid_query`], the one
//! definition the collection's "missing from this set" and the binder set import start from —
//! narrowed to the columns the fold reads. One bounded query (a single set's grid rows),
//! bound parameters through SeaORM's query API, so both backends; everything else is the pure
//! fold in [`super::fold`].

use sea_orm::sea_query::{Expr, SimpleExpr};
use sea_orm::{DatabaseConnection, FromQueryResult, QuerySelect};

use crate::entities::card;
use crate::error::AppError;
use crate::handlers::collection::set_grid_query;

/// The columns of a set printing the fold reads (never the wide row).
#[derive(Debug, Clone, Default, FromQueryResult)]
pub(super) struct StatRow {
    pub id: i32,
    pub external_id: String,
    pub oracle_id: Option<String>,
    pub name: String,
    pub collector_number: String,
    pub collector_number_int: Option<i32>,
    pub rarity: Option<String>,
    pub cmc: Option<f64>,
    pub type_line: Option<String>,
    pub color_identity: Option<String>,
    pub layout: Option<String>,
    pub keywords: Option<String>,
    pub artist: Option<String>,
    pub artist_ids: Option<String>,
    pub reprint: Option<bool>,
    pub price_usd: Option<String>,
    pub price_usd_foil: Option<String>,
    /// The stored faces (`cards.card_faces` JSON), read only when `type_line` or `cmc` is
    /// NULL — a `reversible_card` printing keeps both per face, and the fold then reads the
    /// first face's (deck analysis's `CardFacts::from` fallback). `None` on every other row.
    pub card_faces: Option<String>,
}

/// The grid printings of set `code` (already canonicalised by `load_set`).
pub(super) async fn set_rows(
    db: &DatabaseConnection,
    game: &str,
    code: &str,
) -> Result<Vec<StatRow>, AppError> {
    let codes = [code.to_string()];
    // A `CASE … ELSE NULL`, so only the rows that need the fallback pull their faces JSON.
    let faces_when_factless: SimpleExpr = Expr::case(
        Expr::col((card::Entity, card::Column::TypeLine))
            .is_null()
            .or(Expr::col((card::Entity, card::Column::Cmc)).is_null()),
        Expr::col((card::Entity, card::Column::CardFaces)),
    )
    .finally(Expr::value(Option::<String>::None))
    .into();
    Ok(set_grid_query(game, &codes)
        .select_only()
        .columns([
            card::Column::Id,
            card::Column::ExternalId,
            card::Column::OracleId,
            card::Column::Name,
            card::Column::CollectorNumber,
            card::Column::CollectorNumberInt,
            card::Column::Rarity,
            card::Column::Cmc,
            card::Column::TypeLine,
            card::Column::ColorIdentity,
            card::Column::Layout,
            card::Column::Keywords,
            card::Column::Artist,
            card::Column::ArtistIds,
            card::Column::Reprint,
            card::Column::PriceUsd,
            card::Column::PriceUsdFoil,
        ])
        .column_as(faces_when_factless, "card_faces")
        .into_model::<StatRow>()
        .all(db)
        .await?)
}
