use super::*;
use crate::db::Dialect;
use crate::error::AppError;
use sea_orm::sea_query::{Alias, Expr, PostgresQueryBuilder, Query, SqliteQueryBuilder};

/// Render a parsed query's WHERE clause to inlined SQLite SQL for assertions.
fn sql(input: &str) -> String {
    let cond = parse(input, Dialect::Sqlite).expect("query should parse");
    Query::select()
        .expr(Expr::val(1))
        .from(Alias::new("cards"))
        .cond_where(cond)
        .to_string(SqliteQueryBuilder)
}

/// Render a parsed query's WHERE clause to inlined **Postgres** SQL for assertions,
/// so the per-backend divergences (`~*`, `->>`, `IS TRUE`, `STRPOS`, `$N`
/// placeholders, POSIX integer guard) can be pinned.
fn pg_sql(input: &str) -> String {
    let cond = parse(input, Dialect::Postgres).expect("query should parse");
    Query::select()
        .expr(Expr::val(1))
        .from(Alias::new("cards"))
        .cond_where(cond)
        .to_string(PostgresQueryBuilder)
}

#[test]
fn empty_query_matches_everything() {
    // Empty/whitespace queries impose no column predicate (a trivial match-all).
    for q in ["", "   "] {
        let s = sql(q);
        assert!(!s.contains("LIKE"), "{q:?} -> {s}");
        assert!(!s.contains("IFNULL"), "{q:?} -> {s}");
    }
}

#[test]
fn bare_word_is_name_substring() {
    assert!(sql("bolt").contains("LIKE '%bolt%'"));
}

#[test]
fn multiple_words_and_together() {
    let s = sql("lightning bolt");
    assert!(s.contains("LIKE '%lightning%'"));
    assert!(s.contains("LIKE '%bolt%'"));
    assert!(s.contains("AND"));
}

#[test]
fn quoted_phrase_is_one_term() {
    assert!(sql("\"lightning bolt\"").contains("LIKE '%lightning bolt%'"));
}

#[test]
fn like_wildcards_are_escaped() {
    assert!(sql("50%").contains("LIKE '%50\\%%'"));
    assert!(sql("a_b").contains("LIKE '%a\\_b%'"));
}

#[test]
fn sql_injection_in_name_search_is_escaped_not_interpolated() {
    // A quoted phrase keeps the whole injection payload as one name-substring
    // value. The renderer must double the single quote *inside* the bound
    // literal, so the inlined SQL contains the escaped pattern and never the
    // raw one that would close the string and start a second statement. We
    // assert the exact literal (not just the presence of `''`, which the
    // `COALESCE(col, '')` wrappers emit anyway) so the test actually fails if the
    // value were interpolated unescaped.
    let s = sql(r#""'; DROP TABLE cards;--""#);
    // The bound value is lowercased (LOWER-both case folding), so the payload is
    // lowercase inside the literal — but still escaped, never interpolated raw.
    assert!(
        s.contains("'%''; drop table cards;--%'"),
        "the value's quote must be doubled inside the literal: {s}"
    );
    assert!(
        !s.contains("'%'; drop table cards;--%'"),
        "the raw, unescaped payload must never reach the SQL: {s}"
    );
}

#[test]
fn sql_injection_in_oracle_filter_is_escaped() {
    // Same guarantee for a quoted value inside a typed filter (oracle text).
    let s = sql(r#"o:"'; DROP TABLE cards;--""#);
    assert!(s.contains("LOWER(COALESCE(oracle_text, '')) LIKE"), "{s}");
    assert!(
        s.contains("'%''; drop table cards;--%'"),
        "the value's quote must be doubled inside the literal: {s}"
    );
    assert!(
        !s.contains("'%'; drop table cards;--%'"),
        "the raw, unescaped payload must never reach the SQL: {s}"
    );
}

#[test]
fn deeply_nested_parentheses_are_rejected() {
    // The parenthesis-depth cap guards the public, unauthenticated search route
    // against stack exhaustion. It fires before the token cap (MAX_DEPTH*2 + 1
    // tokens < MAX_TOKENS), so this is a distinct DoS bound that
    // `too_many_tokens_is_rejected` would not catch if it regressed.
    let q = format!(
        "{}a{}",
        "(".repeat(MAX_DEPTH + 2),
        ")".repeat(MAX_DEPTH + 2)
    );
    assert!(
        matches!(parse(&q, Dialect::Sqlite), Err(SearchError::TooComplex)),
        "deep nesting must be rejected as too complex: {:?}",
        parse(&q, Dialect::Sqlite)
    );
}

#[test]
fn search_error_maps_to_422_validation() {
    // Unparseable / unsupported queries surface as 422, never a 500.
    let err: AppError = SearchError::UnknownKey("foo".to_string()).into();
    assert!(matches!(err, AppError::Validation(_)));
}

#[test]
fn malformed_and_unknown_filters_are_rejected() {
    assert!(
        parse("(t:creature", Dialect::Sqlite).is_err(),
        "unbalanced parenthesis"
    );
    assert!(
        parse("boguskey:value", Dialect::Sqlite).is_err(),
        "unknown filter key"
    );
}

#[test]
fn exact_name_has_no_surrounding_wildcards() {
    let s = sql("!\"Lightning Bolt\"");
    // Exact match is LOWER-both, so the bound literal is lowercased and unwrapped.
    assert!(s.contains("LIKE 'lightning bolt'"));
    assert!(!s.contains("%lightning bolt%"));
}

/// How the custom token's art picker sends a name (`slipArtQuery` in the SPA): each word quoted,
/// so whatever is in it is text.
#[test]
fn a_name_sent_with_every_word_quoted_is_never_syntax() {
    for (query, words) in [
        (
            r#""Circle" "of" "Protection:" "Red""#,
            &["%protection:%", "%red%"][..],
        ),
        (r#""B.F.M." "(Big" "Monster)""#, &["%(big%", "%monster)%"]),
        (r#""Fact" "or" "Fiction""#, &["%or%", "%fiction%"]),
        (r#""Henzie" "\"Tool""#, &["%\"tool%"]),
        (
            r#"!"Henzie \"Toolbox\" Torre""#,
            &["'henzie \"toolbox\" torre'"],
        ),
    ] {
        let lowered = sql(query).to_lowercase();
        for word in words {
            assert!(lowered.contains(word), "{query}: {word} in {lowered}");
        }
        assert!(!lowered.contains(" or "), "{query}: {lowered}");
    }
    sql(r#""Who" "//" "What""#);
}

#[test]
fn type_and_oracle_substring() {
    assert!(sql("t:creature").contains("LOWER(COALESCE(type_line, '')) LIKE '%creature%'"));
    assert!(sql("o:flying").contains("LOWER(COALESCE(oracle_text, '')) LIKE '%flying%'"));
}

#[test]
fn color_at_least_uses_has() {
    let s = sql("c:r");
    assert!(s.contains("|| COALESCE(colors, '') ||"));
    assert!(s.contains("LIKE '%,R,%'"));
}

#[test]
fn color_exact_has_and_lacks() {
    let s = sql("c=rw");
    assert!(s.contains("LIKE '%,R,%'"));
    assert!(s.contains("LIKE '%,W,%'"));
    assert!(s.contains("NOT LIKE '%,U,%'"));
    assert!(s.contains("NOT LIKE '%,B,%'"));
    assert!(s.contains("NOT LIKE '%,G,%'"));
}

#[test]
fn color_subset_only_lacks_complement() {
    let s = sql("c<=uw");
    assert!(s.contains("NOT LIKE '%,B,%'"));
    assert!(s.contains("NOT LIKE '%,R,%'"));
    assert!(s.contains("NOT LIKE '%,G,%'"));
    assert!(!s.contains(" LIKE '%,W,%'")); // no positive has() for a subset query
}

#[test]
fn nickname_resolves_to_letters() {
    let s = sql("c>=esper");
    assert!(s.contains("LIKE '%,W,%'"));
    assert!(s.contains("LIKE '%,U,%'"));
    assert!(s.contains("LIKE '%,B,%'"));
}

#[test]
fn colorless_and_multicolor_tokens() {
    assert!(sql("c:c").contains("colors IS NULL"));
    assert!(sql("c!=c").contains("colors IS NOT NULL"));
    assert!(sql("c:m").contains("COALESCE(colors, '') LIKE '%,%'"));
}

#[test]
fn color_count() {
    assert!(sql("c=3").contains("REPLACE(colors, ',', '')"));
}

#[test]
fn identity_uses_its_column() {
    assert!(sql("id:r").contains("COALESCE(color_identity, '') ||"));
    assert!(sql("id<=wu").contains("COALESCE(color_identity, '') ||"));
}

#[test]
fn mana_value_numeric() {
    assert!(sql("mv>=3").contains("cmc >= 3"));
    assert!(sql("cmc:3").contains("cmc = 3"));
    assert!(sql("mv:even").contains("% 2 = 0"));
}

#[test]
fn power_text_and_range() {
    assert!(sql("pow=*").contains("COALESCE(power, '') = '*'"));
    let r = sql("pow>=5");
    // The integer-string guard (SQLite GLOB) lives inside a CASE (CAST in the THEN so a
    // non-numeric value yields NULL instead of erroring) AND is re-ANDed as a total
    // outer guard, so the leaf is 0/1 (never NULL) and `-pow>=5` still matches
    // non-numeric-power rows instead of dropping them.
    assert!(r.contains("GLOB '[0-9]*'"), "{r}");
    assert!(r.contains(") AND (CASE WHEN"), "{r}");
    assert!(r.contains("CAST(power AS REAL) ELSE NULL END >= 5)"), "{r}");
}

#[test]
fn power_cross_column() {
    let s = sql("pow>tou");
    // Both columns' integer-string guards are re-ANDed as total outer guards ahead of
    // the two guarded CASEs, so the leaf stays total and `-pow>tou` negates cleanly.
    assert!(s.contains(") AND (toughness IS NOT NULL"), "{s}");
    assert!(
        s.contains("CAST(power AS REAL) ELSE NULL END > CASE WHEN toughness"),
        "{s}"
    );
    assert!(s.contains("CAST(toughness AS REAL) ELSE NULL END"), "{s}");
}

#[test]
fn prices_cast() {
    // The decimal guard is re-ANDed outside the CASE so the leaf stays total (a missing
    // price fails the guard → 0/1, never NULL) and `-usd<1` still matches unpriced cards.
    let u = sql("usd<1");
    assert!(
        u.contains("(price_usd IS NOT NULL AND price_usd <> '') AND (CASE WHEN"),
        "{u}"
    );
    assert!(
        u.contains("CAST(price_usd AS REAL) ELSE NULL END < 1)"),
        "{u}"
    );
    assert!(sql("tix<=0.25").contains("CAST(price_tix AS REAL) ELSE NULL END <= 0.25"));
}

#[test]
fn year_and_date() {
    assert!(sql("year<=2010").contains("CAST(substr(released_at, 1, 4) AS INTEGER) <= 2010"));
    assert!(sql("date>=2015-01-01").contains("released_at >= '2015-01-01'"));
    assert!(sql("date<2018").contains("released_at < '2018-01-01'"));
    assert!(sql("date=2019").contains("released_at LIKE '2019-%'"));
}

#[test]
fn rarity_eq_and_ordered() {
    assert!(sql("r:mythic").contains("COALESCE(rarity, '') = 'mythic'"));
    let s = sql("r>=rare");
    assert!(s.contains("IN ('rare', 'special', 'mythic', 'bonus')"));
    assert!(sql("r<uncommon").contains("IN ('common')"));
}

#[test]
fn set_and_collector_number() {
    assert!(sql("e:DOM").contains("set_code = 'dom'"));
    // An explicit suffix stays an exact match (Scryfall parity).
    assert!(sql("cn:12a").contains("lower(collector_number) = '12a'"));
    assert!(!sql("cn:12a").contains("LIKE"));
    assert!(sql("cn>=250").contains("collector_number_int >= 250"));
}

#[test]
fn bare_collector_number_matches_single_letter_variants() {
    // `cn:12` matches the number itself *and* its `12a`/`12b`/… lettered variants
    // (issue #479), while the `=` operator stays strictly exact.
    let s = sql("cn:12");
    assert!(s.contains("lower(collector_number) = '12'"), "{s}");
    assert!(s.contains("LIKE '12_'"), "{s}");
    assert!(s.contains("substr(collector_number, 3, 1)"), "{s}");
    assert!(s.contains("BETWEEN 'a' AND 'z'"), "{s}");

    let exact = sql("cn=12");
    assert!(exact.contains("lower(collector_number) = '12'"), "{exact}");
    assert!(!exact.contains("LIKE"), "{exact}");

    // Both values bind (renumbered to `$N`), never a bare `?` that would drop them on PG.
    let pg = pg_sql("cn:12");
    assert!(pg.contains("lower(collector_number) = '12'"), "{pg}");
    assert!(pg.contains("LIKE '12_'"), "{pg}");
    assert!(
        !pg.contains('?'),
        "placeholders must be renumbered on PG: {pg}"
    );
}

#[test]
fn set_type_filter() {
    let s = sql("st:expansion");
    // Resolved via a game-scoped subquery on the set code, not a cards column.
    assert!(s.contains("set_code IN (SELECT code FROM card_sets"), "{s}");
    assert!(s.contains("game = 'mtg'"), "{s}");
    assert!(
        s.contains("LOWER(COALESCE(set_type, '')) = 'expansion'"),
        "{s}"
    );
    // != negates the membership test.
    assert!(sql("st!=promo").contains("set_code NOT IN (SELECT code FROM card_sets"));
    // settype is an alias; Scryfall's st: aliases map to the stored set_type.
    assert!(sql("settype:unset").contains("= 'funny'"));
    assert!(sql("st:boxset").contains("= 'box'"));
}

#[test]
fn set_type_rejects_range_operators() {
    assert!(matches!(
        parse("st>core", Dialect::Sqlite),
        Err(SearchError::UnsupportedOperator { .. })
    ));
}

/// Execute the compiled conditions against a real in-memory SQLite so the
/// cross-table `st:` subquery and the front-face `is:spell` logic are proven
/// on rows, not just asserted against rendered SQL.
#[tokio::test]
async fn set_type_and_spell_run_over_sqlite() {
    use crate::entities::prelude::Card;
    use crate::entities::{card, card_set};
    use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};

    let db = crate::test_support::migrated_memory_db().await;
    let ts: sea_orm::prelude::DateTimeUtc = "2024-01-01T00:00:00Z".parse().unwrap();

    for (code, st) in [("eaa", "expansion"), ("cmm", "commander")] {
        card_set::ActiveModel {
            game: Set("mtg".to_owned()),
            code: Set(code.to_owned()),
            name: Set(format!("Set {code}")),
            set_type: Set(Some(st.to_owned())),
            card_count: Set(0),
            digital: Set(false),
            created_at: Set(ts),
            updated_at: Set(ts),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
    }

    // (set_code, name, type_line, layout). Kazandu Mammoth is a spell//land
    // modal DFC: castable front, Land back — the case the fix protects.
    let cards = [
        ("eaa", "Grizzly Bears", "Creature — Bear", "normal"),
        (
            "eaa",
            "Kazandu Mammoth",
            "Creature — Elephant // Land",
            "modal_dfc",
        ),
        ("eaa", "Forest", "Basic Land — Forest", "normal"),
        ("eaa", "Bear Token", "Creature — Bear", "token"),
        ("eaa", "Lightning Bolt", "Instant", "normal"),
        ("cmm", "Command Tower", "Land", "normal"),
    ];
    for (i, (sc, name, tl, layout)) in cards.iter().enumerate() {
        card::ActiveModel {
            game: Set("mtg".to_owned()),
            external_id: Set(format!("ext-{i}")),
            name: Set((*name).to_owned()),
            set_code: Set((*sc).to_owned()),
            set_name: Set(format!("Set {sc}")),
            collector_number: Set(i.to_string()),
            lang: Set("en".to_owned()),
            type_line: Set(Some((*tl).to_owned())),
            layout: Set(Some((*layout).to_owned())),
            digital: Set(false),
            created_at: Set(ts),
            updated_at: Set(ts),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
    }

    async fn names(db: &DatabaseConnection, q: &str) -> Vec<String> {
        let mut v = Card::find()
            .filter(parse(q, Dialect::Sqlite).expect("parses"))
            .all(db)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect::<Vec<_>>();
        v.sort();
        v
    }

    let eaa = vec![
        "Bear Token",
        "Forest",
        "Grizzly Bears",
        "Kazandu Mammoth",
        "Lightning Bolt",
    ];
    // st: resolves the set's set_type via the card_sets subquery; negation via
    // NOT IN stays exact (set_code is non-null).
    assert_eq!(names(&db, "st:expansion").await, eaa);
    assert_eq!(names(&db, "-st:commander").await, eaa);
    assert_eq!(names(&db, "st:commander").await, vec!["Command Tower"]);
    assert!(names(&db, "st:funny").await.is_empty()); // unknown type -> no rows

    // is:spell keeps the spell//land DFC (front is a creature) and the plain
    // creature/instant; drops the basic land, the Command Tower land, and the
    // token printing.
    assert_eq!(
        names(&db, "is:spell").await,
        vec!["Grizzly Bears", "Kazandu Mammoth", "Lightning Bolt"]
    );
    // is:permanent: everything except the instant.
    assert_eq!(
        names(&db, "is:permanent").await,
        vec![
            "Bear Token",
            "Command Tower",
            "Forest",
            "Grizzly Bears",
            "Kazandu Mammoth",
        ]
    );
}

#[test]
fn lang_any_is_no_filter() {
    assert!(!sql("lang:any").contains("lang ="));
    assert!(sql("lang:japanese").contains("lang = 'ja'"));
}

#[test]
fn is_predicates() {
    assert!(sql("is:split").contains("COALESCE(layout, '') = 'split'"));
    assert!(sql("is:dfc").contains("IN ('transform', 'modal_dfc', 'meld', 'reversible_card')"));
    assert!(sql("is:colorless").contains("colors IS NULL"));
    assert!(sql("is:phyrexian").contains("LIKE '%/P}%'"));
}

#[test]
fn type_derived_is_predicates() {
    let perm = sql("is:permanent");
    assert!(
        perm.contains("LOWER(type_line) LIKE '%creature%'"),
        "{perm}"
    );
    assert!(perm.contains("NOT LIKE '%instant%'"), "{perm}");
    assert!(perm.contains("NOT LIKE '%sorcery%'"), "{perm}");
    // is:spell tests only the FRONT face's type for land-ness, so a spell//land
    // modal DFC (e.g. "Creature — Elephant // Land") is kept, not dropped.
    let spell = sql("is:spell");
    assert!(spell.contains("INSTR(type_line, ' // ')"), "{spell}");
    assert!(spell.contains("NOT LIKE '%land%'"), "{spell}");
    assert!(sql("is:vanilla").contains("oracle_text IS NULL OR oracle_text = ''"));
    // Predicates are total, so not: negates them.
    assert!(sql("not:permanent").contains("NOT"));
    // Still rejects unknown is: values.
    assert!(matches!(
        parse("is:bear", Dialect::Sqlite),
        Err(SearchError::UnsupportedKey(_))
    ));
}

#[test]
fn negation_is_not_wrapped() {
    assert!(sql("-t:land").contains("NOT"));
    assert!(sql("not:transform").contains("NOT"));
}

#[test]
fn boolean_precedence() {
    // a or b c  ==  a OR (b AND c)
    let s = sql("a or b c");
    assert!(s.contains("OR"));
    assert!(s.contains("AND"));
}

#[test]
fn grouping_with_parens() {
    let s = sql("(c:r or c:u) t:instant");
    assert!(s.contains("OR"));
    assert!(s.contains("LOWER(COALESCE(type_line, '')) LIKE '%instant%'"));
}

#[test]
fn case_insensitive_keyword_and_value() {
    assert_eq!(sql("C:R"), sql("c:r"));
}

fn err(input: &str) -> SearchError {
    parse(input, Dialect::Sqlite).expect_err("should be an error")
}

#[test]
fn error_cases() {
    assert!(matches!(err("foo:bar"), SearchError::UnknownKey(_)));
    // Deferred filters (cube #141, Phase-5 aggregates) still 422.
    assert!(matches!(
        err("cube:vintage"),
        SearchError::UnsupportedKey(_)
    ));
    // Oracle tags (#760) are supported now — an empty tag name is still an error, just
    // not an "unsupported filter" one.
    assert!(!matches!(err("otag:\"\""), SearchError::UnsupportedKey(_)));
    assert!(matches!(err("block:rtr"), SearchError::UnsupportedKey(_)));
    assert!(matches!(
        err("set>dom"),
        SearchError::UnsupportedOperator { .. }
    ));
    assert!(matches!(
        err("mana<=2"),
        SearchError::UnsupportedOperator { .. }
    ));
    assert!(matches!(err("t:"), SearchError::MissingValue { .. }));
    assert!(matches!(err("cmc>=x"), SearchError::InvalidValue { .. }));
    assert!(matches!(err("c:x"), SearchError::InvalidValue { .. }));
    assert!(matches!(err("cn>=12a"), SearchError::InvalidValue { .. }));
    assert!(matches!(
        err("r:legendary"),
        SearchError::InvalidValue { .. }
    ));
    assert!(matches!(err(">=3"), SearchError::MissingKey));
    assert!(matches!(err("()"), SearchError::EmptyGroup));
    assert!(matches!(err("(c:r or c:u"), SearchError::UnbalancedParen));
    assert!(matches!(err("a)"), SearchError::UnexpectedToken(_)));
    assert!(matches!(err("a or"), SearchError::UnexpectedEof));
    assert!(matches!(err("\"abc"), SearchError::UnterminatedString));
}

#[test]
fn too_many_tokens_is_rejected() {
    let big = "a ".repeat(MAX_TOKENS + 10);
    assert!(matches!(
        parse(&big, Dialect::Sqlite),
        Err(SearchError::TooComplex)
    ));
}

#[test]
fn mana_containment_with_multiplicity() {
    let s = sql("m:2WW");
    assert!(s.contains("REPLACE(COALESCE(mana_cost, ''), '{2}', '')"));
    assert!(s.contains("REPLACE(COALESCE(mana_cost, ''), '{W}', '')"));
    // {W} appears twice -> threshold 2 * len('{W}') = 6
    assert!(s.contains(">= 6"));
}

#[test]
fn mana_hybrid_normalized() {
    assert!(sql("m:{u/w}").contains("{W/U}"));
}

#[test]
fn mana_exact_is_order_independent_multiset() {
    let s = sql("mana=2WW");
    // Exact = containment (per symbol) + equal total symbol count (3 symbols).
    assert!(s.contains("'}', ''))) = 3"), "{s}");
    assert!(s.contains("'{W}', ''))) >= 6"), "{s}");
    // Not the old order-sensitive string-equality form.
    assert!(!s.contains("= '{2}{W}{W}'"), "{s}");
}

#[test]
fn cmc_parity_rejects_relational_operator() {
    assert!(matches!(
        parse("mv>even", Dialect::Sqlite),
        Err(SearchError::UnsupportedOperator { .. })
    ));
    assert!(sql("mv:even").contains("% 2 = 0"));
}

#[test]
fn oversized_query_is_rejected() {
    let big = "a".repeat(MAX_QUERY_BYTES + 1);
    assert!(matches!(
        parse(&big, Dialect::Sqlite),
        Err(SearchError::TooComplex)
    ));
}

#[test]
fn too_many_mana_symbols_rejected() {
    let q = format!("m:{}", "{W}".repeat(MAX_MANA_SYMBOLS + 1));
    assert!(matches!(
        parse(&q, Dialect::Sqlite),
        Err(SearchError::InvalidValue { .. })
    ));
}

// ----- Column-backed filters (search parity, Phase 2) -----

#[test]
fn keyword_filter_is_comma_delimited_membership() {
    let s = sql("kw:flying");
    assert!(s.contains("keywords"), "{s}");
    assert!(s.contains("'%,flying,%'"), "{s}");
}

#[test]
fn keyword_filter_renders_the_indexed_expression() {
    // `m20240101_000078_add_cards_keywords_trgm_index` builds its GIN trigram index on
    // `array_member_expr("keywords")`. Postgres uses an expression index only while the
    // query renders the *identical* expression, so a drift here silently returns every
    // keyword glossary page to two full scans of `cards`. This is the drift canary: if it
    // fails, the leaf and the migration have diverged — change them together (a new
    // migration rebuilds the index).
    // The literal pin is what lets this fail: the leaf and the migration both render from
    // `array_member_expr`, so an edit to the seam alone keeps every other test green while
    // a migrated Postgres keeps the *old* index. A change here needs a new migration that
    // drops and recreates `idx_cards_keywords_trgm` (`CREATE INDEX IF NOT EXISTS` matches
    // on the name, so a copy-pasted rebuild would be a silent no-op).
    assert_eq!(
        crate::scryfall::search::array_member_expr("keywords"),
        "(',' || LOWER(COALESCE(keywords, '')) || ',')",
        "the kw: expression changed: ship a new migration that drops and recreates \
         idx_cards_keywords_trgm on the new text"
    );
    // And the leaf must keep rendering through the seam, on both backends — the index is
    // Postgres-only, so a Postgres-only divergence in the leaf is the one that matters.
    let expr = format!(
        "{} LIKE",
        crate::scryfall::search::array_member_expr("keywords")
    );
    for s in [sql("kw:flying"), pg_sql("kw:flying")] {
        assert!(
            s.contains(&expr),
            "kw: must render the indexed expression\n  expr: {expr}\n  sql: {s}"
        );
    }
}

#[test]
fn legality_uses_json_extract() {
    let s = sql("f:modern");
    assert!(s.contains("json_extract"), "{s}");
    assert!(s.contains("'$.modern'"), "{s}");
    assert!(s.contains("'legal'") && s.contains("'restricted'"), "{s}");
    assert!(sql("banned:legacy").contains("'banned'"));
    assert!(sql("restricted:vintage").contains("'restricted'"));
}

#[test]
fn finish_and_flag_is_subjects_compile() {
    // foil must not match nonfoil (comma-delimited membership).
    assert!(sql("is:foil").contains("finishes"));
    assert!(sql("is:foil").contains("'%,foil,%'"));
    // …and it also reaches the nonfoil base whose foil lives on a folded `…★` variant
    // (`scryfall::foil_variants`), on both backends — the fold hides that star from every
    // listing, so without this arm `is:foil` would lose those printings entirely.
    for s in [sql("is:foil"), pg_sql("is:foil")] {
        // An uncorrelated semi-join on the persisted, indexed pointer (`m..076`) — never a
        // correlated re-derivation of the pairing rule, which is what made this leaf a full
        // `cards` scan on Postgres, and no longer a correlated `EXISTS`, which planned as a
        // serial per-row subplan.
        assert!(
            s.contains(
                "(cards.id IS NOT NULL AND cards.id IN (SELECT fv.folded_onto_id FROM cards AS fv \
                 WHERE fv.folded_onto_id IS NOT NULL))"
            ),
            "{s}"
        );
        assert!(!s.contains("EXISTS"), "{s}");
        assert!(!s.contains("fv.folded_onto_id = cards.id"), "{s}");
        assert!(
            !s.contains("substr("),
            "the rule must not be re-derived per row: {s}"
        );
    }
    // The foil-*treatment* leaves get the same arm, reaching the folded star's own
    // `promo_types` — otherwise the fold would empty `is:rainbowfoil` the way it would
    // have emptied `is:foil`.
    for s in [sql("is:rainbowfoil"), pg_sql("is:rainbowfoil")] {
        assert!(
            s.contains(
                "cards.id IN (SELECT fv.folded_onto_id FROM cards AS fv \
                 WHERE fv.folded_onto_id IS NOT NULL AND"
            ),
            "{s}"
        );
        assert!(s.contains("LOWER(COALESCE(fv.promo_types, ''))"), "{s}");
        assert!(s.contains("'%,rainbowfoil,%'"), "{s}");
    }
    assert!(sql("is:reprint").contains("reprint IS TRUE"));
    assert!(sql("-is:reprint").contains("NOT"));
    assert!(sql("is:promo").contains("promo IS TRUE"));
    assert!(sql("is:buyabox").contains("promo_types"));
}

#[test]
fn print_detail_filters_compile() {
    assert!(sql("border:borderless").contains("border_color"));
    assert!(sql("stamp:acorn").contains("security_stamp"));
    assert!(sql("wm:izzet").contains("watermark"));
    assert!(sql("a:\"rebecca guay\"").contains("artist"));
    assert!(sql("ft:draw").contains("flavor_text"));
    assert!(sql("has:flavor").contains("flavor_text IS NOT NULL"));
    // frame matches the frame edition OR a frame effect.
    let f = sql("frame:showcase");
    assert!(f.contains("frame_effects"), "{f}");
    assert!(sql("produces:wu").contains("produced_mana"));
    // "Produces nothing" is stored as `""` (a NULL is "not checked yet"), so the colourless
    // operand must read both spellings — see `scryfall::map`.
    let none = sql("produces:c");
    assert!(
        none.contains("produced_mana IS NULL OR produced_mana = ''"),
        "{none}"
    );
    assert!(sql("artists>1").contains("artist_ids"));
}

#[test]
fn art_tag_filter_compiles_to_exists_probe() {
    // `art:` (and aliases) probe the ingest-expanded mapping with a correlated,
    // game-scoped EXISTS — hierarchy resolution happened at ingest, not here.
    let s = sql("atag:squirrel");
    assert!(s.contains("EXISTS"), "{s}");
    assert!(s.contains("card_art_tags"), "{s}");
    assert!(s.contains("'squirrel'"), "{s}");
    assert!(s.contains("illustration_id"), "{s}");
    assert!(s.contains("'mtg'"), "{s}");
    assert!(sql("art:squirrel").contains("card_art_tags"));
    assert!(sql("arttag:squirrel").contains("card_art_tags"));
    // Quoted multi-word input normalizes to Tagger's hyphenated slug shape.
    assert!(
        sql("art:\"Rashida Scalebane\"").contains("'rashida-scalebane'"),
        "{}",
        sql("art:\"Rashida Scalebane\"")
    );
    // `!=` and `-` negate to NOT EXISTS — the leaf is total, so a card with no
    // illustration_id counts as "not tagged", mirroring Scryfall.
    assert!(sql("art!=squirrel").contains("NOT EXISTS"));
    assert!(sql("-art:squirrel").contains("NOT"));
    // The Postgres rendering binds the same probe ($N renumbering happens inside
    // raw_vals; inlined rendering here just confirms it compiles per-backend).
    assert!(pg_sql("atag:squirrel").contains("card_art_tags"));
    // Relational operators are meaningless for tags.
    assert!(matches!(
        err("art>squirrel"),
        SearchError::UnsupportedOperator { .. }
    ));
}

#[test]
fn oracle_tag_filter_compiles_to_exists_probe() {
    // `otag:` (and aliases) probe the ingest-expanded oracle-tag mapping with the same
    // correlated, game-scoped EXISTS as `art:`, joined on the gameplay identity.
    let s = sql("otag:ramp");
    assert!(s.contains("EXISTS"), "{s}");
    assert!(s.contains("card_oracle_tags"), "{s}");
    assert!(s.contains("'ramp'"), "{s}");
    assert!(
        s.contains("card_oracle_tags.oracle_id = cards.oracle_id"),
        "{s}"
    );
    assert!(s.contains("'mtg'"), "{s}");
    assert!(!s.contains("card_art_tags"), "{s}");
    assert!(sql("oracletag:ramp").contains("card_oracle_tags"));
    assert!(sql("function:ramp").contains("card_oracle_tags"));
    // Same slug normalisation as `art:`: a quoted label reads as its hyphenated slug.
    assert!(
        sql("otag:\"Spot Removal\"").contains("'spot-removal'"),
        "{}",
        sql("otag:\"Spot Removal\"")
    );
    // `!=` and `-` negate to NOT EXISTS (the leaf is total).
    assert!(sql("otag!=ramp").contains("NOT EXISTS"));
    assert!(sql("-function:ramp").contains("NOT"));
    // Combines with other leaves like any filter.
    let combined = sql("otag:ramp id<=bg usd<2");
    assert!(combined.contains("card_oracle_tags"), "{combined}");
    assert!(combined.contains("price_usd"), "{combined}");
    assert!(pg_sql("function:ramp").contains("card_oracle_tags"));
    // Relational operators are meaningless for tags.
    assert!(matches!(
        err("otag>ramp"),
        SearchError::UnsupportedOperator { .. }
    ));
}

#[test]
fn deferred_filters_still_422() {
    for q in ["cube:vintage", "devotion:2"] {
        assert!(
            matches!(
                parse(q, Dialect::Sqlite),
                Err(SearchError::UnsupportedKey(_))
            ),
            "{q} should still be unsupported"
        );
    }
}

#[test]
fn result_shaping_directives_are_extracted() {
    // order:/direction:/unique: are pulled out of the filter and don't 422.
    let q = parse_query(
        "c:r order:edhrec direction:desc unique:cards",
        Dialect::Sqlite,
    )
    .unwrap();
    assert_eq!(q.order, Some(SortKey::Edhrec));
    assert_eq!(q.direction, Some(Direction::Desc));
    assert_eq!(q.unique, Some(UniqueMode::Cards));
    // The remaining filter still applies.
    let rendered = Query::select()
        .expr(Expr::val(1))
        .from(Alias::new("cards"))
        .cond_where(q.condition)
        .to_string(SqliteQueryBuilder);
    assert!(rendered.contains("colors"), "{rendered}");
    // Last-one-wins on duplicates.
    assert_eq!(
        parse_query("order:name order:cmc", Dialect::Sqlite)
            .unwrap()
            .order,
        Some(SortKey::Cmc)
    );
    // A negated directive is rejected; an unknown value 422s.
    assert!(matches!(
        parse_query("-order:cmc", Dialect::Sqlite),
        Err(SearchError::InvalidValue { .. })
    ));
    assert!(matches!(
        parse_query("order:bogus", Dialect::Sqlite),
        Err(SearchError::InvalidValue { .. })
    ));
    // parse() (condition-only) simply drops the directives without erroring.
    assert!(parse("order:cmc", Dialect::Sqlite).is_ok());
}

/// Run the new column-backed filters against a real in-memory SQLite so
/// `json_extract` (legalities) and comma-membership (keywords / finishes /
/// promo_types) are proven on rows, not just asserted against rendered SQL.
#[tokio::test]
async fn column_backed_filters_run_over_sqlite() {
    use crate::entities::card;
    use crate::entities::prelude::Card;
    use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};

    let db = crate::test_support::migrated_memory_db().await;
    let ts: sea_orm::prelude::DateTimeUtc = "2024-01-01T00:00:00Z".parse().unwrap();

    // name, keywords, finishes, promo_types, legalities json, reprint, border, artist
    let rows = [
        (
            "Flyer",
            Some("Flying"),
            Some("nonfoil,foil"),
            None,
            Some(r#"{"modern":"legal","legacy":"banned"}"#),
            Some(true),
            Some("black"),
            Some("Rebecca Guay"),
        ),
        (
            "Grounder",
            Some("Trample"),
            Some("nonfoil"),
            None,
            Some(r#"{"modern":"legal","legacy":"legal"}"#),
            Some(false),
            Some("borderless"),
            Some("Someone Else"),
        ),
        (
            "Promoish",
            None,
            Some("foil,etched"),
            Some("buyabox"),
            Some(r#"{"modern":"banned"}"#),
            Some(false),
            Some("black"),
            None,
        ),
    ];
    for (i, &(name, kw, fin, promo, leg, reprint, border, artist)) in rows.iter().enumerate() {
        card::ActiveModel {
            game: Set("mtg".to_owned()),
            external_id: Set(format!("ext-{i}")),
            name: Set(name.to_owned()),
            set_code: Set("tst".to_owned()),
            set_name: Set("TST".to_owned()),
            collector_number: Set(i.to_string()),
            lang: Set("en".to_owned()),
            keywords: Set(kw.map(str::to_owned)),
            finishes: Set(fin.map(str::to_owned)),
            promo_types: Set(promo.map(str::to_owned)),
            legalities: Set(leg.map(str::to_owned)),
            reprint: Set(reprint),
            border_color: Set(border.map(str::to_owned)),
            artist: Set(artist.map(str::to_owned)),
            digital: Set(false),
            created_at: Set(ts),
            updated_at: Set(ts),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
    }

    async fn names(db: &DatabaseConnection, q: &str) -> Vec<String> {
        let mut v = Card::find()
            .filter(parse(q, Dialect::Sqlite).expect("parses"))
            .all(db)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect::<Vec<_>>();
        v.sort();
        v
    }

    assert_eq!(names(&db, "kw:flying").await, vec!["Flyer"]);
    assert_eq!(names(&db, "kw:trample").await, vec!["Grounder"]);
    // Legality via json_extract: banned is excluded from f:, surfaced by banned:.
    assert_eq!(names(&db, "f:legacy").await, vec!["Grounder"]);
    assert_eq!(names(&db, "banned:legacy").await, vec!["Flyer"]);
    assert_eq!(names(&db, "f:modern").await, vec!["Flyer", "Grounder"]);
    // Finish membership: foil matches Flyer & Promoish, not the nonfoil-only card.
    assert_eq!(names(&db, "is:foil").await, vec!["Flyer", "Promoish"]);
    assert_eq!(names(&db, "is:etched").await, vec!["Promoish"]);
    assert_eq!(names(&db, "is:reprint").await, vec!["Flyer"]);
    assert_eq!(names(&db, "is:buyabox").await, vec!["Promoish"]);
    assert_eq!(names(&db, "border:borderless").await, vec!["Grounder"]);
    assert_eq!(names(&db, "a:rebecca").await, vec!["Flyer"]);
    // Negation stays exact/total (nonfoil-only card is the only non-foil).
    assert_eq!(names(&db, "-is:foil").await, vec!["Grounder"]);
}

/// `is:foil` against real rows once a foil-★ variant is in play: the base whose foil
/// Scryfall models as a separate `…★` object answers it (that star is folded out of every
/// listing, so nothing else would), and `-is:foil` correspondingly does not return it. The
/// conservative rule still applies — an orphan star answers on its own `finishes`, and a
/// nonfoil card with no star sibling is not promoted.
#[tokio::test]
async fn is_foil_matches_a_base_whose_foil_is_a_folded_star_variant() {
    use crate::entities::card;
    use crate::entities::prelude::Card;
    use sea_orm::{
        ActiveModelTrait, DatabaseConnection, EntityTrait, IntoActiveModel, QueryFilter,
    };

    let db = crate::test_support::migrated_memory_db().await;
    for (id, name, cn, finishes, oracle) in [
        (1, "Shelter", "1587", "nonfoil", "ora-shelter"),
        (2, "Shelter", "1587★", "foil", "ora-shelter"),
        (3, "Mana Vault", "796★", "foil", "ora-vault"),
        (4, "Plains", "100", "nonfoil", "ora-plains"),
    ] {
        card::Model {
            external_id: format!("ext-{id}"),
            name: name.into(),
            set_code: "sld".into(),
            collector_number: cn.into(),
            finishes: Some(finishes.into()),
            oracle_id: Some(oracle.into()),
            ..crate::test_support::card_model(id)
        }
        .into_active_model()
        .insert(&db)
        .await
        .expect("insert card");
    }
    crate::scryfall::refresh_foil_variant_folds(&db, "mtg")
        .await
        .expect("fold pass");

    async fn numbers(db: &DatabaseConnection, q: &str) -> Vec<String> {
        let mut v: Vec<String> = Card::find()
            .filter(parse(q, Dialect::Sqlite).expect("parses"))
            .all(db)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.collector_number)
            .collect();
        v.sort();
        v
    }

    assert_eq!(
        numbers(&db, "is:foil").await,
        vec!["1587", "1587★", "796★"],
        "the folded base joins the two rows that say `foil` themselves"
    );
    assert_eq!(
        numbers(&db, "-is:foil").await,
        vec!["100"],
        "and drops back out under negation"
    );
}

/// Confirms the sqlx `regexp` feature registers a REGEXP function on SeaORM's
/// SQLite connections (so the o:/…/ regex filters can rely on it) and that the
/// bundled SQLite has the JSON1 `json_extract` used by the legality filters.
#[tokio::test]
async fn sqlite_has_regexp_and_json_functions() {
    use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
    let db = crate::test_support::migrated_memory_db().await;
    let row = db
        .query_one(Statement::from_string(
            DatabaseBackend::Sqlite,
            "SELECT ('abcd' REGEXP 'b.d') AS rx, \
             json_extract('{\"modern\":\"legal\"}', '$.modern') AS jx",
        ))
        .await
        .unwrap()
        .expect("one row");
    let rx: i32 = row.try_get("", "rx").unwrap();
    let jx: String = row.try_get("", "jx").unwrap();
    assert_eq!(rx, 1, "REGEXP function must be registered");
    assert_eq!(jx, "legal", "json_extract must be available");
}

// ----- Structural features (search parity, Phase 3) -----

#[test]
fn regex_literal_compiles_to_regexp() {
    assert!(sql("o:/counter target/").contains("REGEXP"));
    // Case-insensitive prefix is applied to the bound pattern (spaces allowed).
    assert!(
        sql("o:/counter target/").contains("(?i)counter target"),
        "{}",
        sql("o:/counter target/")
    );
    // A bare /…/ is a name-field regex.
    assert!(sql("/^bolt/").contains("COALESCE(name, '') REGEXP"));
    // An escaped slash stays inside the pattern.
    assert!(sql(r"o:/a\/b/").contains(r"(?i)a\/b"));
}

#[test]
fn regex_errors() {
    assert!(matches!(err("o:/foo"), SearchError::UnterminatedRegex));
    assert!(matches!(err("o:/(/"), SearchError::InvalidValue { .. }));
}

#[test]
fn mana_relational_operators() {
    // Strict superset adds a total-symbol-count comparison.
    assert!(sql("m>{R}").contains("> 1"), "{}", sql("m>{R}"));
    assert!(sql("m!={R}").contains("NOT"));
    // Subset (`<`, `<=`) is still unsupported.
    assert!(matches!(
        err("m<=2"),
        SearchError::UnsupportedOperator { .. }
    ));
}

#[test]
fn color_name_words_and_commander_alias() {
    assert_eq!(sql("c:white"), sql("c:w"));
    assert_eq!(sql("id:green"), sql("id:g"));
    // commander:/cmdr: alias the colour-identity column.
    assert!(sql("commander:wu").contains("color_identity"));
}

#[test]
fn pt_defense_and_fulloracle() {
    let s = sql("pt>=6");
    assert!(
        s.contains("power") && s.contains("toughness") && s.contains('+'),
        "{s}"
    );
    assert!(sql("def>3").contains("defense"));
    assert_eq!(sql("fulloracle:draw"), sql("o:draw"));
}

/// Prove regex actually filters rows through the registered REGEXP function.
#[tokio::test]
async fn regex_filter_runs_over_sqlite() {
    use crate::entities::card;
    use crate::entities::prelude::Card;
    use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};

    let db = crate::test_support::migrated_memory_db().await;
    let ts: sea_orm::prelude::DateTimeUtc = "2024-01-01T00:00:00Z".parse().unwrap();
    for (i, (name, oracle)) in [
        ("Tapper", "{T}: Add {G}."),
        ("Drawer", "Draw a card."),
        ("Bolt", "Deal 3 damage."),
    ]
    .iter()
    .enumerate()
    {
        card::ActiveModel {
            game: Set("mtg".into()),
            external_id: Set(format!("ext-{i}")),
            name: Set((*name).into()),
            set_code: Set("tst".into()),
            set_name: Set("TST".into()),
            collector_number: Set(i.to_string()),
            lang: Set("en".into()),
            oracle_text: Set(Some((*oracle).into())),
            digital: Set(false),
            created_at: Set(ts),
            updated_at: Set(ts),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
    }

    async fn names(db: &DatabaseConnection, q: &str) -> Vec<String> {
        let mut v = Card::find()
            .filter(parse(q, Dialect::Sqlite).expect("parses"))
            .all(db)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect::<Vec<_>>();
        v.sort();
        v
    }

    // Regex over oracle text: anchored + case-insensitive.
    assert_eq!(names(&db, r"o:/^\{T\}/").await, vec!["Tapper"]);
    assert_eq!(names(&db, "o:/draw a card/").await, vec!["Drawer"]);
    // A bare /…/ regexes the name.
    assert_eq!(names(&db, "/bolt/").await, vec!["Bolt"]);
}

// ----- Sibling-print aggregates (search parity, Phase 5) -----

#[test]
fn print_count_filters_compile() {
    // Uncorrelated: one grouped pass over the game's oracle ids (`m..090`'s index), never a
    // per-row subquery joined back on `cards.oracle_id` — that ran once per candidate row and
    // took 75–95 s a request on prod.
    for s in [sql("prints>=2"), pg_sql("prints>=2")] {
        assert!(
            s.contains(
                "cards.oracle_id IN (SELECT c2.oracle_id FROM cards c2 WHERE c2.game = 'mtg' \
                 AND c2.oracle_id IS NOT NULL GROUP BY c2.oracle_id HAVING COUNT(*) >= 2)"
            ),
            "{s}"
        );
        assert!(s.contains("c2.oracle_id IS NOT NULL"), "{s}");
        assert!(!s.contains("= cards.oracle_id"), "no correlation: {s}");
        assert!(!s.contains("c2.id = cards.id"), "no correlation: {s}");
    }
    // The fixed counts are `CASE` branches, never `OR` arms (an `OR`'d `cards`-only arm is
    // pushed below the holdings LEFT JOIN and flips a small collection to a Seq Scan of
    // `cards`): an orphaned holdings row (all-NULL `cards`) counts 0, a NULL-oracle card 1,
    // each a literal decided in Rust — no extra bind. With neither matching, the bare guarded
    // `IN` (the `CASE` tips `sort=set` deep catalog pages into a set-index walk).
    for (q, orphan, lone) in [
        ("prints>=2", false, false),
        ("prints>=20", false, false),
        ("prints=1", false, true),
        ("prints<3", true, true),
        ("prints!=1", true, false),
        ("prints!=2", true, true),
        ("prints=0", true, false),
        ("prints>=0", true, true),
        ("sets>5", false, false),
        ("sets=1", false, true),
    ] {
        let lit = |b: bool| if b { "TRUE" } else { "FALSE" };
        for s in [sql(q), pg_sql(q)] {
            assert!(!s.contains(" OR "), "no OR arm: {q}: {s}");
            if orphan || lone {
                let head = format!(
                    "(CASE WHEN cards.id IS NULL THEN {} WHEN cards.oracle_id IS NULL THEN {} \
                     ELSE cards.oracle_id IN (SELECT c2.oracle_id",
                    lit(orphan),
                    lit(lone)
                );
                assert!(s.contains(&head), "{q}: {s}");
            } else {
                assert!(!s.contains("CASE"), "{q}: {s}");
                assert!(
                    s.contains("(cards.oracle_id IS NOT NULL AND cards.oracle_id IN (SELECT"),
                    "{q}: {s}"
                );
            }
        }
    }
    let s = sql("sets>1");
    assert!(s.contains("HAVING COUNT(DISTINCT c2.set_code) > 1"), "{s}");
    let s = pg_sql("sets>5");
    assert!(s.contains("HAVING COUNT(DISTINCT c2.set_code) > 5"), "{s}");
}

/// prints/sets count a card's printings via the oracle_id-sibling subquery.
#[tokio::test]
async fn print_count_filters_run_over_sqlite() {
    use crate::entities::card;
    use crate::entities::prelude::Card;
    use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};

    let db = crate::test_support::migrated_memory_db().await;
    let ts: sea_orm::prelude::DateTimeUtc = "2024-01-01T00:00:00Z".parse().unwrap();
    // o1 is reprinted across two sets; o2 has a single printing; one card has no
    // oracle id (its own sole sibling).
    for (i, (name, set, oracle)) in [
        ("Rep A", "s1", Some("o1")),
        ("Rep B", "s2", Some("o1")),
        ("Solo", "s1", Some("o2")),
        ("Nul", "s1", None),
    ]
    .iter()
    .enumerate()
    {
        card::ActiveModel {
            game: Set("mtg".into()),
            external_id: Set(format!("ext-{i}")),
            name: Set((*name).into()),
            set_code: Set((*set).into()),
            set_name: Set("S".into()),
            collector_number: Set(i.to_string()),
            lang: Set("en".into()),
            oracle_id: Set(oracle.map(str::to_owned)),
            digital: Set(false),
            created_at: Set(ts),
            updated_at: Set(ts),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
    }

    async fn names(db: &DatabaseConnection, q: &str) -> Vec<String> {
        let mut v = Card::find()
            .filter(parse(q, Dialect::Sqlite).expect("parses"))
            .all(db)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect::<Vec<_>>();
        v.sort();
        v
    }

    assert_eq!(names(&db, "prints>=2").await, vec!["Rep A", "Rep B"]);
    assert_eq!(names(&db, "prints=1").await, vec!["Nul", "Solo"]);
    assert_eq!(names(&db, "sets>1").await, vec!["Rep A", "Rep B"]);
    // Negation stays exact/total.
    assert_eq!(names(&db, "-prints>1").await, vec!["Nul", "Solo"]);
    // The lone-card (NULL oracle) arm, both ways.
    assert_eq!(
        names(&db, "prints>=1").await,
        vec!["Nul", "Rep A", "Rep B", "Solo"]
    );
    assert!(names(&db, "prints=0").await.is_empty());
    assert_eq!(names(&db, "-prints>=2").await, vec!["Nul", "Solo"]);
    assert_eq!(names(&db, "sets=1").await, vec!["Nul", "Solo"]);
    assert_eq!(names(&db, "-sets=1").await, vec!["Rep A", "Rep B"]);
}

/// Regression (F1): a negated numeric-stat / price range must stay TOTAL, so a card
/// with a non-numeric stat (`*`, `X`) or no price is INCLUDED by the negation rather
/// than dropped. A leaf that only lived inside a `CASE … ELSE NULL` went NULL for
/// those rows, and `NOT NULL` is NULL (not true), silently excluding them — this test
/// exists because no execution-level negation test caught that.
#[tokio::test]
async fn negation_over_non_numeric_and_unpriced_stays_total_over_sqlite() {
    use crate::entities::card;
    use crate::entities::prelude::Card;
    use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};

    let db = crate::test_support::migrated_memory_db().await;
    let ts: sea_orm::prelude::DateTimeUtc = "2024-01-01T00:00:00Z".parse().unwrap();

    // NonNumeric: power/toughness are `*` (non-numeric) and it has no USD price.
    // Numeric: plain-integer power/toughness and a sub-$1 price — the row the ranges
    // actually match, so each negation must EXCLUDE it and keep only NonNumeric.
    for (i, name, power, toughness, usd) in [
        (0, "NonNumeric", "*", "*", None),
        (1, "Numeric", "6", "6", Some("0.50")),
    ] {
        card::ActiveModel {
            game: Set("mtg".into()),
            external_id: Set(format!("ext-{i}")),
            name: Set(name.into()),
            set_code: Set("tst".into()),
            set_name: Set("TST".into()),
            collector_number: Set(i.to_string()),
            lang: Set("en".into()),
            power: Set(Some(power.into())),
            toughness: Set(Some(toughness.into())),
            price_usd: Set(usd.map(str::to_owned)),
            digital: Set(false),
            created_at: Set(ts),
            updated_at: Set(ts),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
    }

    async fn names(db: &DatabaseConnection, q: &str) -> Vec<String> {
        let mut v = Card::find()
            .filter(parse(q, Dialect::Sqlite).expect("parses"))
            .all(db)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect::<Vec<_>>();
        v.sort();
        v
    }

    // Each negation matches the non-numeric-stat / unpriced card (leaf is total-false
    // there, so NOT → true) and excludes the numeric/priced one (leaf true → NOT → false).
    assert_eq!(names(&db, "-pow>=5").await, vec!["NonNumeric"]);
    assert_eq!(names(&db, "-pt>5").await, vec!["NonNumeric"]);
    assert_eq!(names(&db, "-usd<1").await, vec!["NonNumeric"]);
}

// ----- Postgres dialect: pin the per-backend divergent SQL -----

#[test]
fn placeholders_renumber_only_on_postgres() {
    // Postgres renumbers `?`→`$N` left-to-right; SQLite is untouched. A `?` inside a
    // single-quoted string literal is left alone.
    assert_eq!(Dialect::Postgres.placeholders("a ? b ? c"), "a $1 b $2 c");
    assert_eq!(Dialect::Sqlite.placeholders("a ? b ? c"), "a ? b ? c");
    assert_eq!(
        Dialect::Postgres.placeholders("x = '?' AND y = ?"),
        "x = '?' AND y = $1"
    );
}

#[test]
fn pg_name_substring_is_lower_coalesce_and_bound() {
    let s = pg_sql("bolt");
    // LOWER-both case fold; the value is bound (renumbered to a `$N`), never a bare `?`.
    assert!(s.contains("LOWER(COALESCE(name, '')) LIKE '%bolt%'"), "{s}");
    assert!(
        !s.contains("LIKE ?"),
        "placeholder must be renumbered on PG: {s}"
    );
}

#[test]
fn pg_regex_uses_ci_operator() {
    let s = pg_sql("o:/foo/");
    assert!(s.contains("~*"), "{s}");
    assert!(!s.contains("REGEXP"), "{s}");
}

#[test]
fn text_leaves_render_the_trgm_indexed_expression() {
    // `m20240101_000027_add_cards_trgm_search_indexes` builds its GIN trigram indexes on
    // `indexed_text_expr(col)` for each of `TRGM_INDEXED_TEXT_COLUMNS`. Postgres uses an
    // expression index only while the query renders the *identical* expression, so this is
    // the drift canary for every leaf meant to ride them: the substring/exact `LIKE` on both
    // backends and — Postgres only — the `/regex/` form (`LOWER(COALESCE(col, '')) ~*`).
    // The literal pin is what lets this fail: the leaves and the migration both render from
    // the seam, so an edit to it alone keeps every other test green while a migrated
    // Postgres keeps the *old* index. A change here needs a new migration that drops and
    // recreates `idx_cards_{name,type_line,oracle_text}_trgm`.
    assert_eq!(
        crate::scryfall::search::indexed_text_expr("name"),
        "LOWER(COALESCE(name, ''))",
        "the trigram-indexed expression changed: ship a new migration that drops and \
         recreates the m..027 indexes on the new text"
    );
    assert_eq!(
        crate::scryfall::search::TRGM_INDEXED_TEXT_COLUMNS,
        ["name", "type_line", "oracle_text"]
    );
    for (q, col) in [
        ("bolt", "name"),
        ("name:/^bolt/", "name"),
        ("/^bolt/", "name"),
        ("t:/dragon$/", "type_line"),
        ("o:/whenever .* dies/", "oracle_text"),
    ] {
        let expr = crate::scryfall::search::indexed_text_expr(col);
        let pg = pg_sql(q);
        assert!(
            pg.contains(&expr),
            "{q} must render {expr} on Postgres: {pg}"
        );
        if q.contains('/') {
            assert!(pg.contains(&format!("{expr} ~* ")), "{pg}");
            // SQLite has no trigram index: its regex subject is unchanged.
            let lite = sql(q);
            assert!(
                lite.contains(&format!("COALESCE({col}, '') REGEXP")),
                "{lite}"
            );
            assert!(!lite.contains(&format!("{expr} REGEXP")), "{lite}");
        } else {
            assert!(pg.contains(&format!("{expr} LIKE")), "{pg}");
            assert!(sql(q).contains(&format!("{expr} LIKE")), "{q}");
        }
    }
    // Un-indexed text columns keep the plain subject (no index to reach, no per-row LOWER).
    for (q, col) in [
        ("ft:/storm/", "flavor_text"),
        ("a:/guay/", "artist"),
        ("wm:/izzet/", "watermark"),
    ] {
        let pg = pg_sql(q);
        assert!(pg.contains(&format!("COALESCE({col}, '') ~* ")), "{pg}");
        assert!(!pg.contains("LOWER("), "{pg}");
    }
}

#[test]
fn pg_legality_uses_jsonb_arrow_and_bare_key() {
    let pg = pg_sql("f:standard");
    assert!(pg.contains("::jsonb ->>"), "{pg}");
    // The bound json key is the bare format name on Postgres, not a SQLite JSONPath.
    assert!(pg.contains("'standard'"), "{pg}");
    assert!(!pg.contains("'$.standard'"), "{pg}");
    // SQLite still uses json_extract with the `$.fmt` JSONPath.
    let lite = sql("f:standard");
    assert!(
        lite.contains("json_extract(legalities, '$.standard')"),
        "{lite}"
    );
}

#[test]
fn pg_integer_guard_is_posix_regex_inside_case() {
    let s = pg_sql("pow>2");
    assert!(s.contains("~ '^[0-9]+$'"), "{s}");
    assert!(!s.contains("GLOB"), "{s}");
    // The POSIX guard is also re-ANDed outside the CASE (F1 totality) on Postgres.
    assert!(s.contains("~ '^[0-9]+$') AND (CASE WHEN"), "{s}");
    assert!(s.contains("CAST(power AS REAL) ELSE NULL END > 2"), "{s}");
}

#[test]
fn pg_prices_cast_has_decimal_guard() {
    // Postgres's strict CAST hard-errors on a non-decimal string, so the price CAST is
    // guarded by a decimal-shape POSIX regex, re-ANDed outside the CASE (F1 totality).
    let s = pg_sql("usd<1");
    assert!(s.contains(r"~ '^[0-9]+(\.[0-9]+)?$'"), "{s}");
    assert!(
        s.contains("CAST(price_usd AS REAL) ELSE NULL END < 1"),
        "{s}"
    );
}

#[test]
fn pg_spell_uses_strpos() {
    let s = pg_sql("is:spell");
    assert!(s.contains("STRPOS("), "{s}");
    assert!(!s.contains("INSTR("), "{s}");
}

#[test]
fn pg_boolean_flag_is_true() {
    assert!(pg_sql("is:fullart").contains("full_art IS TRUE"));
}

#[test]
fn pg_multi_placeholder_fragment_binds_all_values_in_order() {
    // A multi-`?` clause per symbol: the renumber must preserve argument order, so
    // every value is bound (non-empty) and the placeholders are sequential `$N`.
    let cond = parse("m:2WW", Dialect::Postgres).expect("parses");
    // `Expr::cust("1")` is a raw fragment (not a bound value), so every bound value
    // in the built statement comes from the mana clauses only.
    let (rendered, values) = Query::select()
        .expr(Expr::cust("1"))
        .from(Alias::new("cards"))
        .cond_where(cond)
        .build(PostgresQueryBuilder);
    // {2}×1 and {W}×2 → two containment clauses, each binding (symbol, threshold).
    assert_eq!(values.0.len(), 4, "all four values bound: {rendered}");
    assert!(
        rendered.contains("$1") && rendered.contains("$4"),
        "{rendered}"
    );
    assert!(
        !rendered.contains(" ?"),
        "no bare `?` left on PG: {rendered}"
    );
}

// ----- The exact-artist leaf (`a=`, `compile/artist.rs`) -----

#[test]
fn artist_exact_renders_one_delimited_like_on_both_backends() {
    let expr = "(' & ' || REPLACE(LOWER(COALESCE(artist, '')), ' // ', ' & ') || ' & ') LIKE";
    let lite = sql(r#"a="Ann Lee""#);
    assert!(lite.contains(expr), "{lite}");
    assert!(lite.contains(r"'% & ann lee & %'"), "{lite}");
    let pg = pg_sql(r#"artist="Ann Lee""#);
    assert!(pg.contains(expr), "{pg}");
    assert!(pg.contains(r"'% & ann lee & %'"), "{pg}");
    // The needle's own ` // ` is read as ` & `, its LIKE metacharacters escaped.
    assert!(sql(r#"a="A_1 // 50%""#).contains(r"'% & a\_1 & 50\% & %'"));
    // `a:` stays the substring leaf, and a regex stays a regex under `=`.
    assert!(sql(r#"a:"Ann Lee""#).contains("LOWER(COALESCE(artist, '')) LIKE '%ann lee%'"));
    assert!(sql("a=/guay/").contains("COALESCE(artist, '') REGEXP"));
    assert!(pg_sql("a=/guay/").contains("COALESCE(artist, '') ~* "));
}

#[test]
fn artist_exact_reads_only_the_artist_column() {
    // On Postgres `artist` rides `m..089`'s `idx_cards_listing` INCLUDE list (full at the
    // 32-column cap) and `artist_ids` does not: a leaf reading it would take every `a=`
    // listing off the index-only path. No subquery, no join either.
    for s in [sql(r#"a="Ann Lee""#), pg_sql(r#"a="Ann Lee""#)] {
        let lowered = s.to_lowercase();
        assert!(!lowered.contains("artist_ids"), "{s}");
        assert!(
            !lowered.contains("(select") && !lowered.contains("join"),
            "{s}"
        );
        assert_eq!(lowered.matches("artist").count(), 1, "{s}");
    }
}
