//! The opener as a **draft dealer**: the packs a booster draft hands round its table, from
//! the one engine ([`super::open::open_packs`]) — no second drawing implementation, the same
//! bounds refused before anything is drawn, the same second-pass row filter.
//!
//! A draft needs `players × packs_per_player` packs. One copy of a product opens a fixed
//! number of packs (`sealed_packs.quantity`, summed), so the dealer opens
//! `ceil(needed / per_copy)` copies and keeps the first `needed` packs in dealt order — and
//! since pack *n* of an opening is the same pack whatever `copies` was, the deal is a pure
//! function of `(product, seed, needed)`.
//!
//! Only a product whose every pack is a **draft-style** booster ([`DRAFT_BOOSTER_CODES`])
//! can be drafted: a collector or set booster is not built to be passed, and the draftable
//! product list ([`crate::handlers::tools::draft`]) filters on the same codes.

use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, QuerySelect, QueryTrait};

use crate::entities::{booster_config, product, sealed_pack};
use crate::error::AppError;

use super::{MAX_PACKS_PER_OPENING, load_boosters, load_card_responses, open::open_packs};
use crate::state::AppState;

/// MTGJSON booster codes a draft is played with: today's `play` booster, the `draft` booster
/// it replaced, and `default` — older sets' only (draft) booster.
pub(crate) const DRAFT_BOOSTER_CODES: &[&str] = &["play", "draft", "default"];

/// The packs dealt for one draft, each `(internal card id, dealt off a foil sheet)` in
/// dealt order. Internal ids never reach the wire from here.
pub(crate) struct DraftPacks {
    pub packs: Vec<Vec<(i32, bool)>>,
}

/// Deal `needed` packs of `product` with `seed`. `422` for a product with no booster data,
/// one whose packs aren't all draft boosters, or a draft needing more packs than the
/// opener's bound (the copies it would open, counted before anything is drawn); the
/// opener's own card bound is checked by the engine, also before drawing. The caller has
/// validated `game` and loaded `product`.
pub(crate) async fn product_draft_packs(
    state: &AppState,
    game: &str,
    product: &product::Model,
    seed: u32,
    needed: u32,
) -> Result<DraftPacks, AppError> {
    let read = load_boosters(state, game, product.id).await?;
    let per_copy: u32 = read.packs.iter().map(|p| p.quantity).sum();
    if read.packs.is_empty() || per_copy == 0 {
        return Err(AppError::Validation(
            "this product has no booster data to draft with".to_string(),
        ));
    }
    if let Some(pack) = read
        .packs
        .iter()
        .find(|p| !DRAFT_BOOSTER_CODES.contains(&p.config.code.as_str()))
    {
        return Err(AppError::Validation(format!(
            "this product opens {} boosters, which aren't drafted; pick a product of draft or \
             play boosters",
            pack.config.name.as_deref().unwrap_or(&pack.config.code)
        )));
    }
    let needed = needed.max(1);
    let copies = needed.div_ceil(per_copy);
    let opened = u64::from(copies) * u64::from(per_copy);
    if opened > u64::from(MAX_PACKS_PER_OPENING) {
        return Err(AppError::Validation(format!(
            "this draft needs {needed} packs, which means opening {copies} of this product \
             ({opened} packs); the pack opener's limit is {MAX_PACKS_PER_OPENING} — seat fewer \
             players or open fewer packs each"
        )));
    }
    let plan = open_packs(&read.packs, &read.index, seed, copies)?;
    let responses = load_card_responses(state, game, &plan.card_ids()).await?;
    let mut packs = plan.into_packs(&responses);
    packs.truncate(needed as usize);
    Ok(DraftPacks { packs })
}

/// The condition "this product can be drafted": it opens at least one booster, and every
/// booster it opens is draft-style. Two `IN` subqueries over `sealed_packs` (indexed on
/// `(game, product_id)`) joined to `booster_configs` by primary key — bounded and indexed,
/// never a per-row subplan.
pub(crate) fn draftable_product_condition(game: &str) -> Condition {
    let opens_draft = sealed_pack::Entity::find()
        .select_only()
        .column(sealed_pack::Column::ProductId)
        .filter(sealed_pack::Column::Game.eq(game))
        .filter(
            sealed_pack::Column::ConfigId.in_subquery(
                booster_config::Entity::find()
                    .select_only()
                    .column(booster_config::Column::Id)
                    .filter(booster_config::Column::Game.eq(game))
                    .filter(booster_config::Column::Code.is_in(DRAFT_BOOSTER_CODES.to_vec()))
                    .into_query(),
            ),
        )
        .into_query();
    let opens_other = sealed_pack::Entity::find()
        .select_only()
        .column(sealed_pack::Column::ProductId)
        .filter(sealed_pack::Column::Game.eq(game))
        .filter(
            sealed_pack::Column::ConfigId.in_subquery(
                booster_config::Entity::find()
                    .select_only()
                    .column(booster_config::Column::Id)
                    .filter(booster_config::Column::Game.eq(game))
                    .filter(booster_config::Column::Code.is_not_in(DRAFT_BOOSTER_CODES.to_vec()))
                    .into_query(),
            ),
        )
        .into_query();
    Condition::all()
        .add(product::Column::Id.in_subquery(opens_draft))
        .add(product::Column::Id.not_in_subquery(opens_other))
}
