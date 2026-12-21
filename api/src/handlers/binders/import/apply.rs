//! Running an import against a binder: read what the plan needs (the last taken slot, and for
//! a linked binder the collection's free copies — under the allocation's locks on a real
//! import), plan it ([`super::plan`]), refuse exactly what the plan reports, and write it
//! through the placement's own statements (`cards::place_in` — the linked allocation, the
//! `add_to_collection` adjust and the reservation release included) plus the reservations.

use sea_orm::sea_query::{Condition, Expr};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, JoinType, QueryFilter,
    QuerySelect, RelationTrait, Set,
};

use crate::entities::prelude::{BinderCard, BinderReservation, CollectionItem};
use crate::entities::{binder, binder_card, binder_reservation, card, collection_item};
use crate::error::AppError;
use crate::handlers::collection::grid_id;

use super::super::allocation::{
    FinishKey, NOT_IN_COLLECTION, allocated_counts, allocated_rows, lock_collection_rows,
    owned_counts,
};
use super::super::cards::{PlaceMode, place_in};
use super::super::now;
use super::plan::{Entry, Fill, Inventory, Plan, Want, plan, start_position};
use super::source::Source;
use super::{
    BinderImportFill, BinderImportOrder, BinderImportPlan, BinderImportSpec, BinderImportStart,
};

/// Grid ids per held-printings read (two `IN` lists each), and reservations per insert.
const CHUNK: usize = 500;

/// An import's options, defaults applied and checked against the binder's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImportOptions {
    pub order: BinderImportOrder,
    pub fill: Fill,
    pub leave_gaps: bool,
    pub start: BinderImportStart,
    pub add_to_collection: bool,
}

/// Apply the defaults (`fill`: `owned` linked / `all` standalone) and refuse what a binder of
/// this kind can't do: `fill: "owned"` on a standalone binder (it never reads the
/// collection), `add_to_collection` on a standalone binder or with `fill: "owned"`.
pub(crate) fn resolve_options(
    spec: &BinderImportSpec,
    linked: bool,
    add_to_collection: bool,
) -> Result<ImportOptions, AppError> {
    let fill = spec.fill.unwrap_or(if linked {
        BinderImportFill::Owned
    } else {
        BinderImportFill::All
    });
    if add_to_collection && !linked {
        return Err(AppError::Validation(
            "add_to_collection applies only to a binder linked to your collection".to_string(),
        ));
    }
    let fill = match (linked, fill) {
        (false, BinderImportFill::Owned) => {
            return Err(AppError::Validation(
                "a standalone binder never reads your collection, so it can only import with \
                 fill \"all\""
                    .to_string(),
            ));
        }
        (false, BinderImportFill::All) => Fill::Standalone,
        (true, BinderImportFill::Owned) => {
            if add_to_collection {
                return Err(AppError::Validation(
                    "add_to_collection applies only with fill \"all\" — fill \"owned\" places \
                     only cards you already have"
                        .to_string(),
                ));
            }
            Fill::LinkedOwned
        }
        (true, BinderImportFill::All) => Fill::LinkedAll,
    };
    Ok(ImportOptions {
        order: spec.order.unwrap_or_default(),
        fill,
        leave_gaps: spec.leave_gaps.unwrap_or(false),
        start: spec.start.unwrap_or_default(),
        add_to_collection,
    })
}

/// The binder an import is planned against: an existing one (`binder_id`) or a new, empty
/// one (`None`).
#[derive(Debug, Clone)]
pub(crate) struct Target {
    pub user_id: i32,
    pub game: String,
    pub linked: bool,
    pub page_size: i32,
    pub binder_id: Option<i32>,
}

impl Target {
    pub(crate) fn of(binder: &binder::Model) -> Self {
        Self {
            user_id: binder.user_id,
            game: binder.game.clone(),
            linked: binder.linked,
            page_size: binder.rows * binder.cols,
            binder_id: Some(binder.id),
        }
    }
}

/// The highest filled or reserved **page** slot of `binder_id`, if any. Cover pockets
/// (negative positions) are left out: an import never touches the cover, so a binder holding
/// only cover cards imports from slot `0` and `start_position` is never negative.
async fn last_taken<C: ConnectionTrait>(conn: &C, binder_id: i32) -> Result<Option<i32>, AppError> {
    let filled: Option<Option<i32>> = BinderCard::find()
        .select_only()
        .column_as(Expr::col(binder_card::Column::Position).max(), "last")
        .filter(binder_card::Column::BinderId.eq(binder_id))
        .filter(binder_card::Column::Position.gte(0))
        .into_tuple()
        .one(conn)
        .await?;
    let reserved: Option<Option<i32>> = BinderReservation::find()
        .select_only()
        .column_as(
            Expr::col(binder_reservation::Column::Position).max(),
            "last",
        )
        .filter(binder_reservation::Column::BinderId.eq(binder_id))
        .filter(binder_reservation::Column::Position.gte(0))
        .into_tuple()
        .one(conn)
        .await?;
    Ok(filled.flatten().max(reserved.flatten()))
}

/// The collection's free copies for `wants`' grid rows: the caller's held printings of
/// those rows (a held foil-★ shares its base's), owned minus allocated across every linked
/// binder of the game. With `lock` (a real write, on its transaction after the binder lock)
/// the held rows are write-locked first, ascending — the allocation seam's rule — so a
/// concurrent placement of one of them queues and the counts read here are final. The one
/// definition of a "free copy" — the import and the fill-the-gaps route both read it.
pub(crate) async fn inventory<C: ConnectionTrait>(
    conn: &C,
    user_id: i32,
    game: &str,
    wants: &[Want],
    lock: bool,
) -> Result<Inventory, AppError> {
    let mut grids: Vec<i32> = wants.iter().map(|e| e.grid_id).collect();
    grids.sort_unstable();
    grids.dedup();
    let mut held: Vec<(i32, i32)> = Vec::new();
    for chunk in grids.chunks(CHUNK) {
        let rows: Vec<(i32, Option<i32>)> = CollectionItem::find()
            .select_only()
            .column(card::Column::Id)
            .column(card::Column::FoldedOntoId)
            .join(JoinType::InnerJoin, collection_item::Relation::Card.def())
            .filter(collection_item::Column::UserId.eq(user_id))
            .filter(collection_item::Column::Game.eq(game))
            .filter(
                Condition::any()
                    .add(card::Column::Id.is_in(chunk.iter().copied()))
                    .add(card::Column::FoldedOntoId.is_in(chunk.iter().copied())),
            )
            .into_tuple()
            .all(conn)
            .await?;
        held.extend(
            rows.into_iter()
                .map(|(id, folded)| (id, grid_id(id, folded))),
        );
    }
    let mut held_ids: Vec<i32> = held.iter().map(|(id, _)| *id).collect();
    held_ids.sort_unstable();
    held_ids.dedup();
    if lock {
        lock_collection_rows(conn, user_id, game, &held_ids).await?;
    }
    let owned = owned_counts(conn, user_id, game, &held_ids).await?;
    let allocated = allocated_counts(&allocated_rows(conn, user_id, game, &held_ids).await?);
    Ok(Inventory::new(&held, &owned, &allocated))
}

/// Plan `entries` (already ordered) into `target`. Reads only; `lock` as [`inventory`].
pub(crate) async fn compute_plan<C: ConnectionTrait>(
    conn: &C,
    target: &Target,
    entries: &[Entry],
    options: &ImportOptions,
    lock: bool,
) -> Result<Plan, AppError> {
    let last = match target.binder_id {
        Some(binder_id) => last_taken(conn, binder_id).await?,
        None => None,
    };
    let start = start_position(last, target.page_size, options.start);
    let mut stock = match options.fill {
        Fill::Standalone => Inventory::default(),
        Fill::LinkedOwned | Fill::LinkedAll => {
            let wants: Vec<Want> = entries.iter().map(Entry::want).collect();
            inventory(conn, target.user_id, &target.game, &wants, lock).await?
        }
    };
    Ok(plan(
        entries,
        options.fill,
        &mut stock,
        options.leave_gaps,
        start,
    ))
}

/// The plan's wire shape.
pub(crate) fn plan_body(source_name: &str, plan: &Plan) -> BinderImportPlan {
    BinderImportPlan {
        source_name: source_name.to_string(),
        total: plan.total,
        placed: plan.placements.len() as i64,
        reserved: plan.reservations.len() as i64,
        uncovered: plan.uncovered,
        start_position: plan.start,
        slots_needed: plan.slots_needed,
        slots_available: plan.slots_available,
        fits: plan.fits,
    }
}

/// Refuse exactly what the plan reports: nothing to import, too big for the binder (never
/// truncated), or copies the collection can't cover without `add_to_collection`.
fn refuse(plan: &Plan, add_to_collection: bool) -> Result<(), AppError> {
    if plan.placements.is_empty() && plan.reservations.is_empty() {
        return Err(AppError::Validation(
            "nothing to import: none of these cards has a free copy in your collection (every \
             copy you own may already be in a linked binder) — leave gaps, or fill \"all\""
                .to_string(),
        ));
    }
    if !plan.fits {
        return Err(AppError::Validation(format!(
            "the import needs {} slots from slot {}, but the binder has only {} left",
            plan.slots_needed, plan.start, plan.slots_available
        )));
    }
    if plan.uncovered > 0 && !add_to_collection {
        let total = plan.uncovered;
        return Err(AppError::CodedValidation {
            code: NOT_IN_COLLECTION,
            message: format!(
                "{total} of these copies {} not in your collection (or already in another \
                 linked binder) — set add_to_collection to add them",
                if total == 1 { "is" } else { "are" }
            ),
        });
    }
    Ok(())
}

/// Import `source` (entries already ordered) into `binder` on its write transaction — opened
/// by `begin_binder_write`, or the create's own for a new binder. All or nothing: returns the
/// plan carried out and the copies added to the collection (the caller pays the collection
/// bump after commit when non-zero).
pub(crate) async fn import_in(
    txn: &DatabaseTransaction,
    binder: &binder::Model,
    source: &Source,
    options: &ImportOptions,
) -> Result<(BinderImportPlan, i64), AppError> {
    let plan = compute_plan(txn, &Target::of(binder), &source.entries, options, true).await?;
    refuse(&plan, options.add_to_collection)?;

    let placements: Vec<(Option<i32>, FinishKey)> = plan
        .placements
        .iter()
        .map(|(position, key)| (Some(*position), *key))
        .collect();
    let added = if placements.is_empty() {
        0
    } else {
        let mode = PlaceMode {
            add_to_collection: options.add_to_collection,
            reserved_only: false,
        };
        place_in(txn, binder, &placements, mode).await?.1
    };

    let created = now();
    let rows: Vec<binder_reservation::ActiveModel> = plan
        .reservations
        .iter()
        .map(|(position, card_id)| binder_reservation::ActiveModel {
            binder_id: Set(binder.id),
            position: Set(*position),
            card_id: Set(*card_id),
            created_at: Set(created),
            ..Default::default()
        })
        .collect();
    for chunk in rows.chunks(CHUNK) {
        BinderReservation::insert_many(chunk.to_vec())
            .exec(txn)
            .await?;
    }
    Ok((plan_body(&source.name, &plan), added))
}
