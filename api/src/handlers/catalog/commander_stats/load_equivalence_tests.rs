//! The narrowed scan and the collapsed combo reads answer exactly what the wide-row scan and
//! the four `combos` scans + the named per-card group did; those original shapes are kept here
//! as the reference implementation.

use sea_orm::{ActiveModelTrait, IntoActiveModel, QueryTrait, Statement};

use super::*;
use crate::test_support::{card_model, card_set_model, migrated_memory_db};

const GAME: &str = "mtg";

/// The reference: a wide row through `CardFacts::from(&card::Model)`, as the scan read it.
fn legacy_printing(model: &card::Model, set_dates: &HashMap<String, String>) -> Printing {
    let facts = CardFacts::from(model);
    Printing {
        key: identity_key(model.oracle_id.as_deref(), &model.name),
        external_id: model.external_id.clone(),
        name: model.name.clone(),
        reversible: model.layout.as_deref() == Some(REVERSIBLE_LAYOUT),
        released: model
            .released_at
            .clone()
            .or_else(|| set_dates.get(&model.set_code).cloned()),
        eligible: can_lead_commander_deck(&facts),
        legality: status_of(&facts, "commander"),
        identity: mask(
            split_csv(model.color_identity.clone())
                .iter()
                .map(String::as_str),
        ),
        edhrec_rank: model.edhrec_rank,
    }
}

async fn legacy_scan(db: &DatabaseConnection, game: &str) -> Vec<Printing> {
    let set_dates = set_release_dates(db, game).await.unwrap();
    listed_printings(Dialect::Sqlite, game)
        .filter(could_lead(Dialect::Sqlite))
        .order_by_asc(card::Column::Id)
        .all(db)
        .await
        .unwrap()
        .iter()
        .map(|model| legacy_printing(model, &set_dates))
        .collect()
}

async fn legacy_game_changers(db: &DatabaseConnection, game: &str) -> Vec<Printing> {
    let set_dates = set_release_dates(db, game).await.unwrap();
    catalog_cards(game)
        .filter(card::Column::GameChanger.eq(true))
        .all(db)
        .await
        .unwrap()
        .iter()
        .map(|model| legacy_printing(model, &set_dates))
        .collect()
}

fn debug_all<T: std::fmt::Debug>(items: &[T]) -> Vec<String> {
    let mut out: Vec<String> = items.iter().map(|i| format!("{i:?}")).collect();
    out.sort();
    out
}

async fn insert(db: &DatabaseConnection, model: card::Model) {
    model
        .into_active_model()
        .reset_all()
        .insert(db)
        .await
        .expect("insert card");
}

const FACES: &str = r#"[{"name":"Front","mana_cost":"{2}{G}","type_line":"Legendary Creature — Elf","oracle_text":"Front text.","power":"2","toughness":"3"},{"name":"Back","mana_cost":"","type_line":"Legendary Land","oracle_text":"Back text."}]"#;

/// A catalog covering every `CardFacts` input: a fully populated legend, multi-faced rows
/// with no top level (type line / text / box / cost read off the faces), a reversible
/// printing, a background, a "can be your commander" face, banned / not-legal / no
/// legality, Game Changer flags, a set-date fallback, a folded foil-★ and another game.
async fn seed_cards(db: &DatabaseConnection) {
    card_set::Model {
        released_at: Some("2019-05-03".into()),
        ..card_set_model("tst")
    }
    .into_active_model()
    .reset_all()
    .insert(db)
    .await
    .expect("insert set");
    // A bare row: no type line at all, so the prefilter lets it through.
    insert(db, card_model(1)).await;
    let legal = r#"{"commander":"legal","vintage":"legal"}"#;
    let full = |id: i32| card::Model {
        oracle_id: Some(format!("o-{id}")),
        name: format!("Legend {id}"),
        type_line: Some("Legendary Creature — Human Wizard".into()),
        oracle_text: Some("Partner\nFlying".into()),
        power: Some("2".into()),
        toughness: Some("2".into()),
        card_faces: Some(FACES.into()),
        color_identity: Some("U,R".into()),
        cmc: Some(3.0),
        legalities: Some(legal.into()),
        game_changer: Some(true),
        token_parts: Some(
            r#"[{"name":"Treasure","type_line":"Token Artifact — Treasure"}]"#.into(),
        ),
        mana_cost: Some("{1}{U}{R}".into()),
        produced_mana: Some("U,R".into()),
        layout: Some("normal".into()),
        released_at: Some("2021-02-05".into()),
        edhrec_rank: Some(id * 10),
        ..card_model(id)
    };
    for id in 2..=4 {
        insert(db, full(id)).await;
    }
    // A reprint of 2 (same oracle), banned, newer.
    insert(
        db,
        card::Model {
            external_id: "ext-2b".into(),
            legalities: Some(r#"{"commander":"banned"}"#.into()),
            released_at: Some("2023-01-01".into()),
            game_changer: Some(false),
            ..full(20)
        },
    )
    .await;
    // Multi-faced, nothing at the top level: every fallback through the faces.
    insert(
        db,
        card::Model {
            oracle_id: Some("o-mdfc".into()),
            name: "Front // Back".into(),
            card_faces: Some(FACES.into()),
            color_identity: Some("G".into()),
            legalities: Some(legal.into()),
            layout: Some("modal_dfc".into()),
            ..card_model(5)
        },
    )
    .await;
    // Reversible: its card's oracle id, no top-level type line.
    insert(
        db,
        card::Model {
            oracle_id: Some("o-2".into()),
            name: "Legend 2 // Legend 2".into(),
            card_faces: Some(FACES.into()),
            layout: Some(REVERSIBLE_LAYOUT.into()),
            legalities: Some(legal.into()),
            ..card_model(6)
        },
    )
    .await;
    // A background; a "can be your commander" planeswalker (text on the faces only); a
    // not-legal legend; a legend with no legality; a non-legend (prefiltered out); an
    // unparseable faces/token/legality blob.
    for (id, type_line, text, faces, legalities) in [
        (
            7,
            Some("Legendary Enchantment — Background"),
            Some("Commander creatures you own have menace."),
            None,
            Some(legal),
        ),
        (
            8,
            None,
            None,
            Some(
                r#"[{"name":"Walker","type_line":"Legendary Planeswalker — X","oracle_text":"X can be your commander."}]"#,
            ),
            Some(legal),
        ),
        (
            9,
            Some("Legendary Creature — Token"),
            Some(""),
            None,
            Some(r#"{"commander":"not_legal"}"#),
        ),
        (10, Some("Legendary Creature — Elf"), None, None, None),
        (11, Some("Creature — Elf"), Some("Elf."), None, Some(legal)),
        (
            12,
            Some("Legendary Creature — Ooze"),
            Some("Ooze."),
            Some("not json"),
            Some("not json"),
        ),
    ] {
        insert(
            db,
            card::Model {
                oracle_id: Some(format!("o-{id}")),
                type_line: type_line.map(str::to_owned),
                oracle_text: text.map(str::to_owned),
                card_faces: faces.map(str::to_owned),
                legalities: legalities.map(str::to_owned),
                color_identity: Some(if id % 2 == 0 {
                    "B".into()
                } else {
                    String::new()
                }),
                power: (id == 10).then(|| "1".into()),
                toughness: (id == 10).then(|| "1".into()),
                token_parts: (id == 12).then(|| "not json".into()),
                produced_mana: (id == 12).then(String::new),
                game_changer: (id == 9).then_some(true),
                edhrec_rank: (id == 7).then_some(5),
                ..card_model(id)
            },
        )
        .await;
    }
    // A folded foil-★ of 3 (out of both scans), and a legend of another game.
    insert(
        db,
        card::Model {
            external_id: "ext-3s".into(),
            folded_onto_id: Some(3),
            ..full(13)
        },
    )
    .await;
    insert(
        db,
        card::Model {
            game: "other".into(),
            ..full(14)
        },
    )
    .await;
}

#[tokio::test]
async fn the_narrow_scan_judges_every_printing_as_the_wide_row_did() {
    let db = migrated_memory_db().await;
    seed_cards(&db).await;
    for game in [GAME, "other", "nope"] {
        let narrow = scan_printings(&db, game).await.unwrap();
        assert_eq!(debug_all(&narrow), debug_all(&legacy_scan(&db, game).await));
        let changers = game_changers(&db, game).await.unwrap().unwrap_or_default();
        assert_eq!(
            debug_all(&changers),
            debug_all(&legacy_game_changers(&db, game).await)
        );
    }
    let mtg = scan_printings(&db, GAME).await.unwrap();
    assert_eq!(mtg.len(), 12, "the non-legend and the folded ★ are out");
    assert!(mtg.iter().filter(|p| p.eligible).count() >= 6);
}

#[tokio::test]
async fn the_narrow_row_builds_the_wide_rows_card_facts() {
    let db = migrated_memory_db().await;
    seed_cards(&db).await;
    let rows: Vec<ScanRow> = narrow(card::Entity::find())
        .order_by_asc(card::Column::Id)
        .into_model()
        .all(&db)
        .await
        .unwrap();
    let models = card::Entity::find()
        .order_by_asc(card::Column::Id)
        .all(&db)
        .await
        .unwrap();
    assert_eq!(rows.len(), models.len());
    for (row, model) in rows.iter().zip(&models) {
        assert_eq!(
            format!("{:?}", CardFacts::from_columns(row.facts())),
            format!("{:?}", CardFacts::from(model)),
        );
    }
}

// --- combos ---

async fn insert_combo(
    db: &DatabaseConnection,
    game: &str,
    external: &str,
    identity: &str,
    bracket: &str,
    legal: bool,
    pieces: &[(&str, &str)],
) {
    let combo = combo::ActiveModel {
        game: sea_orm::Set(game.into()),
        external_id: sea_orm::Set(external.into()),
        color_identity: sea_orm::Set(identity.into()),
        mana_needed: sea_orm::Set(String::new()),
        mana_value_needed: sea_orm::Set(None),
        prerequisites: sea_orm::Set(String::new()),
        description: sea_orm::Set(String::new()),
        notes: sea_orm::Set(String::new()),
        popularity: sea_orm::Set(0),
        bracket_tag: sea_orm::Set(bracket.into()),
        piece_count: sea_orm::Set(pieces.len() as i32),
        template_count: sea_orm::Set(0),
        templates: sea_orm::Set("[]".into()),
        produces: sea_orm::Set("[]".into()),
        commander_legal: sea_orm::Set(legal),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("insert combo");
    for (position, (oracle, name)) in pieces.iter().enumerate() {
        combo_piece::ActiveModel {
            game: sea_orm::Set(game.into()),
            combo_id: sea_orm::Set(combo.id),
            oracle_id: sea_orm::Set((*oracle).into()),
            name: sea_orm::Set((*name).into()),
            quantity: sea_orm::Set(1),
            must_be_commander: sea_orm::Set(false),
            zone_locations: sea_orm::Set("B".into()),
            position: sea_orm::Set(position as i32),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("insert piece");
    }
}

/// The reference: the four `combos` scans and the named per-card group, as they were.
async fn legacy_combo_groups(db: &DatabaseConnection, game: &str) -> Option<ComboGroups> {
    if !combo_data_available(db, game).await.unwrap() {
        return None;
    }
    let combos = || Combo::find().filter(combo::Column::Game.eq(game));
    use sea_orm::PaginatorTrait;
    let total = combos().count(db).await.unwrap();
    let commander_legal = combos()
        .filter(combo::Column::CommanderLegal.eq(true))
        .count(db)
        .await
        .unwrap();
    let by_identity: Vec<(String, i64)> = combos()
        .select_only()
        .column(combo::Column::ColorIdentity)
        .column_as(combo::Column::Id.count(), "n")
        .group_by(combo::Column::ColorIdentity)
        .into_tuple()
        .all(db)
        .await
        .unwrap();
    let by_bracket: Vec<(String, i64)> = combos()
        .select_only()
        .column(combo::Column::BracketTag)
        .column_as(combo::Column::Id.count(), "n")
        .group_by(combo::Column::BracketTag)
        .into_tuple()
        .all(db)
        .await
        .unwrap();
    let by_card: Vec<PieceGroup> = ComboPiece::find()
        .select_only()
        .column(combo_piece::Column::OracleId)
        .column_as(combo_piece::Column::Name.min(), "name")
        .expr_as(
            Func::count_distinct(Expr::col(combo_piece::Column::ComboId)),
            "n",
        )
        .filter(combo_piece::Column::Game.eq(game))
        .group_by(combo_piece::Column::OracleId)
        .into_tuple()
        .all(db)
        .await
        .unwrap();
    Some(ComboGroups {
        total,
        commander_legal,
        by_identity,
        by_bracket,
        by_card,
    })
}

/// Everything the landscape reads off the groups: the totals and the three folds.
fn answer(groups: Option<ComboGroups>) -> Option<String> {
    let g = groups?;
    Some(format!(
        "{} {} {:?} {:?} {:?}",
        g.total,
        g.commander_legal,
        combos::by_identity(&g.by_identity),
        combos::by_bracket(&g.by_bracket),
        combos::top_cards(g.by_card),
    ))
}

/// 60 oracle ids over 150 combos: many count ties around the 25th place (decided by name,
/// one card's lowest piece name differing from its others, a later oracle id with an
/// earlier name), a combo listing one card twice (counted once), every identity and bracket
/// spelling (blank, whitespace, reordered letters), and a second game sharing oracle ids.
async fn seed_combos(db: &DatabaseConnection) {
    const IDENTITIES: [&str; 5] = ["W,U", "U,W", "", "W,U,B,R,G", "B"];
    const BRACKETS: [&str; 5] = ["R", "", " ", "C", "S"];
    let name = |o: usize, c: usize| {
        if o == 7 && c.is_multiple_of(2) {
            "Aardvark Variant".to_string()
        } else {
            format!("Card {:02}", (o * 13) % 60)
        }
    };
    for c in 0..150usize {
        let a = (c * 7) % 60;
        let b = (c * 11 + 3) % 60;
        let oracle = |o: usize| format!("oracle-{o:02}");
        let (oa, ob) = (oracle(a), oracle(b));
        let (na, nb) = (name(a, c), name(b, c));
        let mut pieces = vec![(oa.as_str(), na.as_str()), (ob.as_str(), nb.as_str())];
        if c.is_multiple_of(4) {
            pieces.push((oa.as_str(), na.as_str()));
        }
        insert_combo(
            db,
            GAME,
            &format!("c{c}"),
            IDENTITIES[c % 5],
            BRACKETS[(c / 5) % 5],
            !c.is_multiple_of(3),
            &pieces,
        )
        .await;
    }
    for c in 0..4usize {
        let oracle = format!("oracle-{c:02}");
        insert_combo(
            db,
            "other",
            &format!("x{c}"),
            "G",
            "E",
            c == 0,
            &[(oracle.as_str(), "Other Name"), ("oracle-99", "Zed")],
        )
        .await;
    }
}

#[tokio::test]
async fn the_collapsed_combo_reads_answer_as_the_original_scans() {
    let db = migrated_memory_db().await;
    seed_combos(&db).await;
    for game in [GAME, "other", "nope"] {
        let new = combo_groups(&db, game).await.unwrap();
        let old = legacy_combo_groups(&db, game).await;
        assert_eq!(answer(new), answer(old), "game {game}");
    }
    let groups = combo_groups(&db, GAME).await.unwrap().unwrap();
    assert_eq!(groups.total, 150);
    assert!(
        groups.by_card.len() > combos::TOP_CARDS && groups.by_card.len() < 60,
        "only the cards that can make the cut are named: {}",
        groups.by_card.len()
    );
}

#[test]
fn the_candidates_keep_every_tie_at_the_cut() {
    let counts = |spec: &[i64]| -> Vec<(String, i64)> {
        spec.iter()
            .enumerate()
            .map(|(i, n)| (format!("o{i:02}"), *n))
            .collect()
    };
    // 24 cards above, four tied at the 25th place, two below, one zero.
    let mut spec = vec![9; 24];
    spec.extend([3, 3, 3, 3, 2, 1, 0]);
    let kept = top_card_candidates(counts(&spec));
    assert_eq!(kept.len(), 28);
    assert!(kept.iter().all(|(_, n)| *n >= 3));
    // Fewer positive groups than the cut: every positive one.
    assert_eq!(top_card_candidates(counts(&[2, 0, 1])).len(), 2);
    assert!(top_card_candidates(Vec::new()).is_empty());
}

async fn plan(db: &DatabaseConnection, built: sea_orm::Statement) -> Vec<String> {
    let explain = Statement::from_sql_and_values(
        db.get_database_backend(),
        format!("EXPLAIN QUERY PLAN {}", built.sql),
        built.values.map(|v| v.0).unwrap_or_default(),
    );
    db.query_all(explain)
        .await
        .expect("explain")
        .iter()
        .map(|row| row.try_get::<String>("", "detail").expect("detail"))
        .collect()
}

#[tokio::test]
async fn the_per_card_count_is_an_index_only_walk() {
    let db = migrated_memory_db().await;
    let lines = plan(
        &db,
        piece_counts_query(GAME).build(db.get_database_backend()),
    )
    .await;
    assert!(
        lines
            .iter()
            .any(|l| l.contains("COVERING INDEX idx_combo_pieces_game_oracle_id")),
        "the count reads the index alone: {lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("TEMP B-TREE")),
        "no temp sort for the group or the distinct: {lines:?}"
    );
}
