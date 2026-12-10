import type { BuildablePrecon, Card, CardSet, PreconDeck } from '@/lib/api'

/** A neutral card-printing fixture for component/composable tests. */
export function makeCard(id: string, over: Partial<Card> = {}): Card {
  return {
    id,
    name: 'Island',
    set_code: 'tst',
    set_name: 'Test Set',
    collector_number: '1',
    rarity: 'common',
    lang: 'en',
    released_at: '2024-01-01',
    mana_cost: null,
    cmc: 0,
    type_line: 'Basic Land — Island',
    oracle_text: null,
    power: null,
    toughness: null,
    loyalty: null,
    color_identity: ['U'],
    colors: [],
    layout: 'normal',
    prices: { usd: '0.25', usd_foil: null, usd_etched: null, eur: null, tix: null },
    has_image: false,
    drop_name: null,
    drop_slug: null,
    drop_noun: null,
    secret_lair_bonus: false,
    secret_lair_spend_incentive: false,
    faces: [],
    legalities: null,
    ...over,
  }
}

/**
 * A neutral `CardSet` fixture for tests: every field defaults to a benign value so a spec
 * only spells out what it asserts on (override the rest via `over`). Shared across the
 * set-grouping / set-tile specs so a new `CardSet` field is one edit here, not three.
 */
export function makeCardSet(code: string, over: Partial<CardSet> = {}): CardSet {
  return {
    code,
    name: code.toUpperCase(),
    set_type: 'expansion',
    released_at: '2024-01-01',
    card_count: 100,
    icon_svg_uri: null,
    parent_set_code: null,
    has_drops: false,
    drop_noun: null,
    has_subtypes: false,
    ...over,
  }
}

/** A neutral precon browse tile (`PreconDeck`) for tests. */
export function makePreconDeck(slug: string, over: Partial<PreconDeck> = {}): PreconDeck {
  return {
    slug,
    game: 'mtg',
    name: 'Eldrazi Unbound',
    set_code: 'cmm',
    set_name: 'Commander Masters',
    deck_type: 'Commander Deck',
    released_at: '2023-08-04',
    color_identity: [],
    card_count: 100,
    sideboard_count: 0,
    price_usd: null,
    face_card: null,
    ...over,
  }
}

/**
 * A "what can I build" ranking row (issue #762) for tests: a 100-card deck, 70 copies held,
 * 12 non-basic cards and 18 basic lands to go, fully priced. Override what a spec asserts on.
 */
export function makeBuildablePrecon(
  slug: string,
  over: Partial<BuildablePrecon> = {},
): BuildablePrecon {
  return {
    precon: makePreconDeck(slug),
    total: 100,
    owned: 70,
    missing_count: 30,
    missing_cards: 30,
    nonbasic_total: 70,
    nonbasic_owned: 58,
    nonbasic_missing_count: 12,
    share: 0.8286,
    missing_cheapest_usd: '41.20',
    missing_unpriced_cards: 0,
    ...over,
  }
}
