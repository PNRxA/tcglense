//! The deletion itself: one transaction that takes the account's lock and empties every
//! per-user table, ending with the `users` row.
//!
//! **Every table is deleted explicitly**, children before parents. Most of them also declare
//! `ON DELETE CASCADE`, but not all (the play tables carry no foreign key to `users` at all),
//! and the order here is what a reader can check. The cascades still matter as a backstop: on
//! Postgres a request already in flight may insert a grandchild (a card into a deck, say) after
//! its table was swept, and deleting the parent takes that row too.
//!
//! **Locking (Postgres; SQLite has one writer, so there it is all moot).** Two rules:
//!
//! 1. *The account row first, `FOR UPDATE`* ([`lock_account`]). That is stronger than the
//!    reset's lock (a no-op `UPDATE`, which lets foreign keys through): it conflicts with the
//!    `FOR KEY SHARE` every insert into a table that references `users` takes. So an insert
//!    already in flight commits before anything here is read, and is swept; a later one waits,
//!    and fails its foreign key once the account is gone. Nothing else is held during that
//!    wait, so it can't be part of a deadlock.
//! 2. *Never wait long for any other lock* ([`LOCK_WAIT`]). Some writers lock a row of the
//!    account's first and only then insert a sibling (a binder placement adding to the
//!    collection, an import updating one card and adding the next). They need the account row
//!    while holding what the sweep needs, and there is no order that suits both them and the
//!    writers that insert first. So the deletion is the one to back off: it rolls back, which
//!    lets them finish, and starts again — well before Postgres's own deadlock detector would
//!    pick a victim, which could be them.
//!
//! **Adding a per-user table means adding it here.** `sweep_tests` reads the live schema,
//! seeds a row in every table that belongs to a user (directly or through a parent) and fails
//! if this leaves one behind.

use std::time::Duration;

use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, IntoSimpleExpr, QueryFilter,
    QueryOrder, QuerySelect, TransactionTrait,
    sea_query::{Expr, Query, SelectStatement},
};
use tokio::time::Instant;

use crate::{
    auth::refresh::require_live_account,
    db::Dialect,
    entities::{
        alert_channel, api_key, binder, binder_card, binder_reservation, cli_auth_code,
        collection_item, collection_product_item, collection_visibility, deck, deck_card,
        deck_folder, deck_section, deck_snapshot, email_token, league, league_match,
        league_match_player, league_player, life_device_change, life_event, life_session,
        life_session_player, oauth_code, oauth_grant, oauth_token, prelude::*, price_alert,
        refresh_token, release_notification, user, wishlist_item, wishlist_product_item,
    },
    error::AppError,
    handlers::tools::play::account::{Departure, remove_account_on},
};

/// The longest the sweep waits for one row lock before it backs off (module docs): far below
/// Postgres's `deadlock_timeout` (1 s unless changed).
const LOCK_WAIT: &str = "SET LOCAL lock_timeout = '250ms'";
/// How long it leaves the writer it backed off for, before trying again.
const RETRY_PAUSE: Duration = Duration::from_millis(100);
/// When it stops trying and answers 503, with nothing deleted. Only a very large import that
/// is still updating cards keeps a row that long.
const GIVE_UP_AFTER: Duration = Duration::from_secs(60);

/// What the caller still has to tell this process's in-memory state once the rows are gone.
#[derive(Debug)]
pub(crate) struct Removed {
    /// Paired devices whose long polls should be woken.
    pub devices: Vec<i32>,
    /// The play tables the account closed or got up from.
    pub play: Departure,
}

/// Delete the account `user_id` and everything it owns, or nothing at all.
///
/// The first statement locks the account row, and the session generation the request was
/// authorized under is judged on the row read under that lock — so a reset that committed since
/// the password was checked refuses this deletion (401). Everything that takes the per-user
/// lock (login and refresh, key creation, the OAuth code exchange, device pairing, taking a
/// play seat) either commits first and is swept, or waits, finds no account and answers 401.
pub(crate) async fn delete_account(
    db: &DatabaseConnection,
    user_id: i32,
    session_version: i64,
) -> Result<Removed, AppError> {
    let started = Instant::now();
    loop {
        match try_delete(db, user_id, session_version).await {
            // Another writer held a row too long: everything was rolled back.
            Err(AppError::ServiceUnavailable(_)) if started.elapsed() < GIVE_UP_AFTER => {
                tokio::time::sleep(RETRY_PAUSE).await;
            }
            outcome => return outcome,
        }
    }
}

/// One attempt, in one transaction. `ServiceUnavailable` = a row lock took longer than
/// [`LOCK_WAIT`] (an error here drops the transaction, which rolls it back).
async fn try_delete(
    db: &DatabaseConnection,
    user_id: i32,
    session_version: i64,
) -> Result<Removed, AppError> {
    let txn = db.begin().await?;
    if lock_account(&txn, user_id).await? != session_version {
        return Err(AppError::Unauthorized("session has expired".to_string()));
    }

    let removed = sweep(&txn, user_id).await?;
    User::delete_many()
        .filter(user::Column::Id.eq(user_id))
        .exec(&txn)
        .await?;
    txn.commit().await?;
    Ok(removed)
}

/// Lock the account row against every other writer, foreign keys included, and answer its
/// session generation (401 when it is already gone). Must be the transaction's first statement
/// (module docs). On Postgres it also bounds every later lock wait of the transaction.
async fn lock_account<C: ConnectionTrait>(db: &C, user_id: i32) -> Result<i64, AppError> {
    let row = User::find_by_id(user_id);
    let row = match Dialect::from_backend(db.get_database_backend()) {
        Dialect::Postgres => {
            let row = row.lock_exclusive().one(db).await?;
            db.execute_unprepared(LOCK_WAIT).await?;
            row
        }
        // SQLite has no row locks: a write first, which takes its one writer lock.
        Dialect::Sqlite => {
            require_live_account(db, user_id).await?;
            row.one(db).await?
        }
    };
    row.map(|user| user.session_version)
        .ok_or_else(|| AppError::Unauthorized("user no longer exists".to_string()))
}

/// Empty every per-user table of `user_id`'s rows, on the caller's transaction (which holds
/// the account lock). The `users` row itself is the caller's.
pub(crate) async fn sweep<C: ConnectionTrait>(db: &C, user_id: i32) -> Result<Removed, AppError> {
    lock_containers(db, user_id).await?;

    // ---- Credentials: everything a password reset revokes, removed outright ----
    let devices = crate::devices::store::revoke_all_for_user(db, user_id).await?;
    let grants = owned(
        OauthGrant,
        oauth_grant::Column::Id,
        oauth_grant::Column::UserId,
        user_id,
    );
    delete_in::<OauthToken, _>(db, oauth_token::Column::GrantId, grants).await?;
    delete_of::<OauthCode, _>(db, oauth_code::Column::UserId, user_id).await?;
    delete_of::<OauthGrant, _>(db, oauth_grant::Column::UserId, user_id).await?;
    delete_of::<ApiKey, _>(db, api_key::Column::UserId, user_id).await?;
    delete_of::<CliAuthCode, _>(db, cli_auth_code::Column::UserId, user_id).await?;
    delete_of::<EmailToken, _>(db, email_token::Column::UserId, user_id).await?;
    delete_of::<RefreshToken, _>(db, refresh_token::Column::UserId, user_id).await?;

    // ---- The online table (no foreign key to `users`: nothing else would remove these) ----
    let play = remove_account_on(db, user_id).await?;

    // ---- Leagues ----
    let leagues = owned(League, league::Column::Id, league::Column::UserId, user_id);
    let matches = Query::select()
        .column(league_match::Column::Id)
        .from(LeagueMatch)
        .and_where(league_match::Column::LeagueId.in_subquery(leagues.clone()))
        .to_owned();
    delete_in::<LeagueMatchPlayer, _>(db, league_match_player::Column::MatchId, matches).await?;
    delete_in::<LeagueMatch, _>(db, league_match::Column::LeagueId, leagues.clone()).await?;
    delete_in::<LeaguePlayer, _>(db, league_player::Column::LeagueId, leagues).await?;
    delete_of::<League, _>(db, league::Column::UserId, user_id).await?;

    // ---- Life-counter games ----
    let sessions = owned(
        LifeSession,
        life_session::Column::Id,
        life_session::Column::UserId,
        user_id,
    );
    delete_in::<LifeDeviceChange, _>(db, life_device_change::Column::SessionId, sessions.clone())
        .await?;
    delete_in::<LifeEvent, _>(db, life_event::Column::SessionId, sessions.clone()).await?;
    delete_in::<LifeSessionPlayer, _>(db, life_session_player::Column::SessionId, sessions).await?;
    delete_of::<LifeSession, _>(db, life_session::Column::UserId, user_id).await?;

    // ---- Decks ----
    let decks = owned(Deck, deck::Column::Id, deck::Column::UserId, user_id);
    delete_in::<DeckCard, _>(db, deck_card::Column::DeckId, decks.clone()).await?;
    delete_in::<DeckSection, _>(db, deck_section::Column::DeckId, decks.clone()).await?;
    delete_in::<DeckSnapshot, _>(db, deck_snapshot::Column::DeckId, decks).await?;
    delete_of::<Deck, _>(db, deck::Column::UserId, user_id).await?;
    delete_of::<DeckFolder, _>(db, deck_folder::Column::UserId, user_id).await?;

    // ---- Binders ----
    let binders = owned(Binder, binder::Column::Id, binder::Column::UserId, user_id);
    delete_in::<BinderCard, _>(db, binder_card::Column::BinderId, binders.clone()).await?;
    delete_in::<BinderReservation, _>(db, binder_reservation::Column::BinderId, binders).await?;
    delete_of::<Binder, _>(db, binder::Column::UserId, user_id).await?;

    // ---- Collection, wish list, and what of them was public ----
    delete_of::<CollectionItem, _>(db, collection_item::Column::UserId, user_id).await?;
    delete_of::<CollectionProductItem, _>(db, collection_product_item::Column::UserId, user_id)
        .await?;
    delete_of::<WishlistItem, _>(db, wishlist_item::Column::UserId, user_id).await?;
    delete_of::<WishlistProductItem, _>(db, wishlist_product_item::Column::UserId, user_id).await?;
    delete_of::<CollectionVisibility, _>(db, collection_visibility::Column::UserId, user_id)
        .await?;

    // ---- Alerts ----
    delete_of::<PriceAlert, _>(db, price_alert::Column::UserId, user_id).await?;
    delete_of::<ReleaseNotification, _>(db, release_notification::Column::UserId, user_id).await?;
    delete_of::<AlertChannel, _>(db, alert_channel::Column::UserId, user_id).await?;

    Ok(Removed { devices, play })
}

/// Take the row locks the account's other writers take **first**, before touching any child
/// row: a deck, binder, league or life-game write locks its container and then its rows, so
/// taking them here in the same order means waiting for one still in flight once, before any
/// work is done, rather than meeting it half-way through the sweep. Holdings rows are locked in
/// ascending card id, the order every multi-row writer of them uses. This does not rule a
/// deadlock out by itself — such a writer may go on to insert a row that needs the account row
/// held here — which is what the bounded wait is for (module docs). (SQLite's one writer lock
/// is already held, so there these are no-ops.)
async fn lock_containers<C: ConnectionTrait>(db: &C, user_id: i32) -> Result<(), AppError> {
    lock_of::<League, _>(db, league::Column::UserId, user_id).await?;
    lock_of::<LifeSession, _>(db, life_session::Column::UserId, user_id).await?;
    lock_of::<Deck, _>(db, deck::Column::UserId, user_id).await?;
    lock_of::<Binder, _>(db, binder::Column::UserId, user_id).await?;
    CollectionItem::find()
        .select_only()
        .column(collection_item::Column::Id)
        .filter(collection_item::Column::UserId.eq(user_id))
        .order_by_asc(collection_item::Column::CardId)
        .lock_exclusive()
        .into_tuple::<i32>()
        .all(db)
        .await?;
    WishlistItem::find()
        .select_only()
        .column(wishlist_item::Column::Id)
        .filter(wishlist_item::Column::UserId.eq(user_id))
        .order_by_asc(wishlist_item::Column::CardId)
        .lock_exclusive()
        .into_tuple::<i32>()
        .all(db)
        .await?;
    Ok(())
}

/// Lock every row of `E` whose `owner` column is `user_id` (the portable no-op `UPDATE`).
async fn lock_of<E: EntityTrait, C: ConnectionTrait>(
    db: &C,
    owner: E::Column,
    user_id: i32,
) -> Result<(), AppError> {
    E::update_many()
        .col_expr(owner, Expr::col(owner).into_simple_expr())
        .filter(owner.eq(user_id))
        .exec(db)
        .await?;
    Ok(())
}

/// Delete every row of `E` whose `owner` column is `user_id`.
async fn delete_of<E: EntityTrait, C: ConnectionTrait>(
    db: &C,
    owner: E::Column,
    user_id: i32,
) -> Result<(), AppError> {
    E::delete_many().filter(owner.eq(user_id)).exec(db).await?;
    Ok(())
}

/// Delete every row of `E` whose `parent` column is one of the ids `parents` selects.
async fn delete_in<E: EntityTrait, C: ConnectionTrait>(
    db: &C,
    parent: E::Column,
    parents: SelectStatement,
) -> Result<(), AppError> {
    E::delete_many()
        .filter(parent.in_subquery(parents))
        .exec(db)
        .await?;
    Ok(())
}

/// `SELECT id FROM entity WHERE owner = user_id`: the parents a [`delete_in`] works over.
fn owned<E: EntityTrait>(
    entity: E,
    id: E::Column,
    owner: E::Column,
    user_id: i32,
) -> SelectStatement {
    Query::select()
        .column(id)
        .from(entity)
        .and_where(owner.eq(user_id))
        .to_owned()
}
