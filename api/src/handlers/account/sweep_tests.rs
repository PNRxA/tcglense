//! The drift guard for [`super::sweep`]: does deleting an account still empty **every** table
//! that belongs to a user?
//!
//! Nothing here lists the per-user tables. They are read off the live, fully migrated schema —
//! a table belongs to a user when a column names an account, or when a foreign key leads to a
//! table that does — and each gets a row for a victim and one for a bystander, written with
//! foreign keys **off** so no `ON DELETE CASCADE` can do the sweep's work for it. A row that
//! names the account *and* must hang off a parent (a seat, in a room) gets a parent owned by a
//! third account, so only its own column can lead the sweep to it. A migration
//! that adds a per-user table therefore fails [`the_sweep_empties_every_per_user_table`] until
//! the sweep deletes it.
//!
//! The one shape the schema can't reveal is a child linked to a user-owned parent by a plain
//! integer with no foreign key and no account column. So every remaining table must be named in
//! [`SHARED_TABLES`] with the reason it is not a user's, and a new one fails
//! [`every_table_is_either_a_users_or_declared_shared`] until somebody has decided.

use std::collections::{BTreeMap, BTreeSet};

use sea_orm::{ConnectionTrait, DatabaseConnection, Statement, TransactionTrait};

use super::sweep;
use crate::{
    auth::{api_key, refresh},
    error::AppError,
    test_support::{insert_user, migrated_memory_db},
};

const CATALOG: &str = "the card and product catalog, the same for every visitor";

/// Tables an account deletion deliberately leaves alone, and why.
const SHARED_TABLES: &[(&str, &str)] = &[
    ("art_tags", CATALOG),
    ("booster_configs", CATALOG),
    ("booster_sheets", CATALOG),
    ("card_art_tags", CATALOG),
    ("card_fingerprint", CATALOG),
    ("card_oracle_tags", CATALOG),
    ("card_price_history", CATALOG),
    ("card_rulings", CATALOG),
    ("card_sets", CATALOG),
    ("cards", CATALOG),
    ("combo_pieces", CATALOG),
    ("combos", CATALOG),
    ("ingest_state", "bookkeeping of the catalog syncs"),
    (
        "oauth_clients",
        "an app's own registration, made before anyone signs in and shared by every account \
         that approves it; the approvals (`oauth_grants`) are the per-user part",
    ),
    ("oracle_tags", CATALOG),
    ("precon_deck_cards", CATALOG),
    ("precon_decks", CATALOG),
    ("product_price_history", CATALOG),
    ("products", CATALOG),
    ("sealed_components", CATALOG),
    ("sealed_contents", CATALOG),
    ("sealed_packs", CATALOG),
    ("seaql_migrations", "the applied migrations"),
    ("sld_drop_snapshot", CATALOG),
    (
        "users",
        "the account row itself, deleted by `delete_account` right after the sweep",
    ),
];

struct Column {
    name: String,
    kind: String,
    required: bool,
    primary: bool,
}

struct Table {
    columns: Vec<Column>,
    /// Column → the table its foreign key points at.
    links: BTreeMap<String, String>,
}

impl Table {
    fn account_columns(&self) -> Vec<&str> {
        self.columns
            .iter()
            .map(|column| column.name.as_str())
            .filter(|name| names_an_account(name))
            .collect()
    }
}

/// `user_id`, `host_user_id`, `assistant_user_id`, and the names a future table might use.
fn names_an_account(column: &str) -> bool {
    ["user_id", "owner_id", "account_id"]
        .iter()
        .any(|name| column == *name || column.ends_with(&format!("_{name}")))
}

async fn rows(db: &DatabaseConnection, sql: String) -> Vec<sea_orm::QueryResult> {
    db.query_all(Statement::from_string(db.get_database_backend(), sql))
        .await
        .expect("query")
}

async fn schema(db: &DatabaseConnection) -> BTreeMap<String, Table> {
    let mut out = BTreeMap::new();
    let names = rows(
        db,
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'".into(),
    )
    .await;
    for name in names {
        let name: String = name.try_get("", "name").expect("name");
        let columns = rows(db, format!("PRAGMA table_info(\"{name}\")"))
            .await
            .iter()
            .map(|row| Column {
                name: row.try_get("", "name").expect("name"),
                kind: row.try_get::<String>("", "type").expect("type"),
                required: row.try_get::<i32>("", "notnull").expect("notnull") != 0,
                primary: row.try_get::<i32>("", "pk").expect("pk") != 0,
            })
            .collect();
        let links = rows(db, format!("PRAGMA foreign_key_list(\"{name}\")"))
            .await
            .iter()
            .map(|row| {
                (
                    row.try_get("", "from").expect("from"),
                    row.try_get("", "table").expect("table"),
                )
            })
            .collect();
        out.insert(name, Table { columns, links });
    }
    out
}

/// The per-user tables, parents before their children.
fn per_user_tables(schema: &BTreeMap<String, Table>) -> Vec<String> {
    let mut found: BTreeSet<String> = BTreeSet::new();
    loop {
        let more: Vec<String> = schema
            .iter()
            .filter(|(name, _)| *name != "users" && !found.contains(*name))
            .filter(|(_, table)| {
                !table.account_columns().is_empty()
                    || table.links.values().any(|to| found.contains(to))
            })
            .map(|(name, _)| name.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        found.extend(more);
    }
    let mut ordered: Vec<String> = Vec::new();
    while ordered.len() < found.len() {
        let next = found
            .iter()
            .find(|name| {
                !ordered.contains(name)
                    && schema[*name]
                        .links
                        .values()
                        .all(|to| to == *name || !found.contains(to) || ordered.contains(to))
            })
            .expect("the per-user foreign keys have no cycle");
        ordered.push(next.clone());
    }
    ordered
}

#[derive(Clone)]
struct SeededRow {
    table: String,
    /// The primary key's column: `id`, or the foreign key of a one-row-per-parent table.
    key: String,
    id: i32,
}

/// The rows [`seed_everything`] wrote for one account.
struct Seeded {
    rows: Vec<SeededRow>,
    /// The account's row in each table that can be a parent.
    parents: BTreeMap<String, i32>,
}

/// One row per account column, each naming `user_id` on its own and hanging off a parent of
/// `host`'s where it must have one (so a sweep that forgets `play_seats.assistant_user_id` is
/// caught: deleting the account's own rooms doesn't reach it); and one linked to the account's
/// own parents alone, where a row can be the account's that way without naming it. `host` is `None` for the first
/// account only, whose rows then hang off its own.
async fn seed_everything(
    db: &DatabaseConnection,
    schema: &BTreeMap<String, Table>,
    user_id: i32,
    host: Option<&Seeded>,
    next: &mut i32,
) -> Seeded {
    let mut parents: BTreeMap<String, i32> = BTreeMap::new();
    let mut rows = Vec::new();
    for name in per_user_tables(schema) {
        let table = &schema[&name];
        let accounts = table.account_columns();
        // A guest's row: it may name nobody, yet sits under a parent of the account's.
        let may_name_nobody = table
            .columns
            .iter()
            .all(|column| !(column.required && names_an_account(&column.name)));
        let hangs_off_a_parent = table
            .columns
            .iter()
            .filter(|column| column.required)
            .filter_map(|column| table.links.get(&column.name))
            .any(|to| parents.contains_key(to));
        let mut variants: Vec<Option<&str>> = accounts.iter().copied().map(Some).collect();
        if accounts.is_empty() || (may_name_nobody && hangs_off_a_parent) {
            variants.push(None);
        }
        for account in variants {
            *next += 1;
            // The row's own number, or its parent's where the primary key is the foreign key
            // (one state row per card display).
            let mut key = ("id".to_string(), *next);
            let id = *next;
            let (mut columns, mut values) = (Vec::new(), Vec::new());
            for column in &table.columns {
                let owners = match host {
                    Some(host) if account.is_some() => &host.parents,
                    _ => &parents,
                };
                let linked = table
                    .links
                    .get(&column.name)
                    .and_then(|to| owners.get(to))
                    .copied();
                let value = if column.primary {
                    if column.name != "id" {
                        let parent =
                            linked.unwrap_or_else(|| panic!("{name} has an unusual primary key"));
                        key = (column.name.clone(), parent);
                    }
                    key.1.to_string()
                } else if account == Some(column.name.as_str()) {
                    user_id.to_string()
                } else if names_an_account(&column.name) {
                    // Another account column: nobody's, so only the one under test names a user.
                    if !column.required {
                        continue;
                    }
                    "0".to_string()
                } else if let Some(parent) = linked {
                    // A child with an account column of its own is reachable through that
                    // alone: leave its optional parents out.
                    if account.is_some() && !column.required {
                        continue;
                    }
                    parent.to_string()
                } else if !column.required {
                    continue;
                } else if column.kind.to_lowercase().contains("int")
                    || column.kind.to_lowercase().contains("bool")
                {
                    id.to_string()
                } else {
                    format!("'seed-{id}'")
                };
                columns.push(format!("\"{}\"", column.name));
                values.push(value);
            }
            db.execute_unprepared(&format!(
                "INSERT INTO \"{name}\" ({}) VALUES ({})",
                columns.join(", "),
                values.join(", ")
            ))
            .await
            .unwrap_or_else(|err| panic!("seed {name}: {err}"));
            let (key, id) = key;
            parents.insert(name.clone(), id);
            rows.push(SeededRow {
                table: name.clone(),
                key,
                id,
            });
        }
    }
    Seeded { rows, parents }
}

async fn still_there(db: &DatabaseConnection, seeded: &[SeededRow]) -> Vec<String> {
    let mut left = Vec::new();
    for SeededRow { table, key, id } in seeded {
        let found = rows(
            db,
            format!("SELECT {key} FROM \"{table}\" WHERE {key} = {id}"),
        )
        .await;
        if !found.is_empty() {
            left.push(table.clone());
        }
    }
    left
}

#[tokio::test]
async fn the_sweep_empties_every_per_user_table() {
    let db = migrated_memory_db().await;
    let schema = schema(&db).await;
    // The explicit deletes alone, with no cascade to hide a missing one.
    db.execute_unprepared("PRAGMA foreign_keys = OFF")
        .await
        .expect("foreign keys off");
    let victim = insert_user(&db, "victim@example.com").await;
    let bystander = insert_user(&db, "bystander@example.com").await;
    let host = insert_user(&db, "host@example.com").await;
    let mut next = 1000;
    let host = seed_everything(&db, &schema, host, None, &mut next).await;
    let gone = seed_everything(&db, &schema, victim, Some(&host), &mut next)
        .await
        .rows;
    let kept = seed_everything(&db, &schema, bystander, Some(&host), &mut next).await;
    let kept = [kept.rows, host.rows].concat();
    assert_eq!(still_there(&db, &gone).await.len(), gone.len());

    let txn = db.begin().await.expect("begin");
    sweep::sweep(&txn, victim).await.expect("sweep");
    txn.commit().await.expect("commit");

    let left = still_there(&db, &gone).await;
    assert!(
        left.is_empty(),
        "deleting an account leaves its rows behind in {left:?}: delete them in \
         `handlers::account::sweep` (docs/invariants.md, § Auth)"
    );
    assert_eq!(
        still_there(&db, &kept).await.len(),
        kept.len(),
        "deleting one account removed another's rows"
    );
}

#[tokio::test]
async fn every_table_is_either_a_users_or_declared_shared() {
    let schema = schema(&migrated_memory_db().await).await;
    let per_user: BTreeSet<String> = per_user_tables(&schema).into_iter().collect();
    let shared: BTreeSet<String> = SHARED_TABLES.iter().map(|(t, _)| t.to_string()).collect();
    let all: BTreeSet<String> = schema.keys().cloned().collect();

    let undecided: Vec<_> = all
        .iter()
        .filter(|t| !per_user.contains(*t) && !shared.contains(*t))
        .collect();
    assert!(
        undecided.is_empty(),
        "new tables {undecided:?}: if a row belongs to a user, delete it in \
         `handlers::account::sweep` (and give it a foreign key to its parent); otherwise name \
         the table in SHARED_TABLES with the reason"
    );
    let both: Vec<_> = per_user.intersection(&shared).collect();
    assert!(
        both.is_empty(),
        "{both:?} hold user rows; they can't be exempt"
    );
    let stale: Vec<_> = shared.difference(&all).collect();
    assert!(stale.is_empty(), "{stale:?} no longer exist");

    // The scan really finds what it is meant to: a direct, an FK-less and a two-deep one, and
    // one keyed by its parent.
    for table in [
        "decks",
        "play_rooms",
        "play_seats",
        "league_match_players",
        "card_display_states",
    ] {
        assert!(per_user.contains(table), "{table} should read as per-user");
    }
}

#[tokio::test]
async fn a_password_reset_committed_meanwhile_refuses_the_deletion() {
    let db = migrated_memory_db().await;
    let user = insert_user(&db, "raced@example.com").await;
    db.execute_unprepared("UPDATE users SET session_version = 1")
        .await
        .expect("bump");
    let refused = sweep::delete_account(&db, user, 0).await;
    assert!(matches!(refused, Err(AppError::Unauthorized(_))));
    sweep::delete_account(&db, user, 1).await.expect("current");
    let again = sweep::delete_account(&db, user, 1).await;
    assert!(matches!(again, Err(AppError::Unauthorized(_))));
}

/// What a request authorized just before the deletion finds just after it: every writer that
/// takes the account lock answers 401 and writes nothing.
#[tokio::test]
async fn a_writer_that_loses_the_race_is_unauthorized() {
    let db = migrated_memory_db().await;
    let user = insert_user(&db, "late@example.com").await;
    let refresh_token = refresh::issue_refresh_token(&db, user, 0, 30)
        .await
        .expect("issue");
    sweep::delete_account(&db, user, 0).await.expect("delete");

    let unauthorized = |outcome: Result<(), AppError>, what: &str| {
        assert!(
            matches!(
                outcome,
                Err(AppError::Unauthorized(_) | AppError::RefreshRefused(_))
            ),
            "{what}: {outcome:?}"
        );
    };
    unauthorized(
        refresh::issue_refresh_token(&db, user, 0, 30)
            .await
            .map(drop),
        "login",
    );
    unauthorized(
        refresh::rotate(&db, &refresh_token, 30).await.map(drop),
        "refresh",
    );
    unauthorized(
        api_key::issue_for_session(
            &db,
            user,
            0,
            10,
            "late",
            api_key::ApiKeyScope::ReadWrite,
            None,
        )
        .await
        .map(drop),
        "key creation",
    );
    unauthorized(
        crate::devices::pairing::approve(
            &db,
            crate::devices::DeviceKind::Printer,
            user,
            0,
            "ABCD-EFGH",
            "Late printer",
        )
        .await
        .map(drop),
        "device pairing",
    );
    unauthorized(refresh::require_live_account(&db, user).await, "play seat");
    // The emailed-token endpoints are anonymous: "nothing issued", never an error.
    let issued = crate::auth::email_token::issue_with_cooldown(
        &db,
        user,
        crate::auth::email_token::EmailTokenPurpose::ResetPassword,
    )
    .await
    .expect("no error");
    assert!(issued.is_none());
}
