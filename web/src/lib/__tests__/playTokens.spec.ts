import { describe, expect, it } from 'vitest'
import {
  PLAY_TOKEN_PT_MAX,
  PLAY_TOKEN_TEXT_MAX,
  clampTokenCount,
  clampTokenText,
  quickPickFor,
  tokenColors,
  tokenFromCard,
  tokenFromText,
  tokenSearchQuery,
} from '@/lib/playTokens'
import type { Card, CardFace } from '@/lib/api'

function face(overrides: Partial<CardFace> = {}): CardFace {
  return {
    name: 'Face',
    mana_cost: null,
    type_line: null,
    oracle_text: null,
    power: null,
    toughness: null,
    loyalty: null,
    ...overrides,
  }
}

function card(overrides: Partial<Card> = {}): Card {
  return {
    id: '0000-uuid',
    name: 'Soldier',
    set_code: 'tm21',
    set_name: 'M21 Tokens',
    collector_number: '1',
    rarity: 'common',
    lang: 'en',
    released_at: null,
    mana_cost: null,
    cmc: 0,
    type_line: 'Token Creature — Soldier',
    oracle_text: null,
    power: '1',
    toughness: '1',
    loyalty: null,
    color_identity: ['W'],
    colors: ['W'],
    layout: 'token',
    prices: {} as Card['prices'],
    has_image: true,
    drop_name: null,
    drop_slug: null,
    drop_noun: null,
    secret_lair_bonus: false,
    secret_lair_spend_incentive: false,
    faces: [],
    legalities: null,
    ...overrides,
  }
}

/** Rust's `chars().count()`. */
const points = (value: string | null) => Array.from(value ?? '').length

describe('tokenSearchQuery', () => {
  it('keeps ordinary tokens on t:token', () => {
    expect(tokenSearchQuery('token', '  Soldier ')).toBe('t:token (Soldier)')
  })

  it('groups the term, so an `or` in a card name stays inside the mode scope', () => {
    expect(tokenSearchQuery('card', 'Fact or Fiction')).toBe(
      'not:token -layout:emblem -layout:art_series unique:cards (Fact or Fiction)',
    )
    expect(tokenSearchQuery('token', '   ')).toBe('t:token')
  })

  it('finds emblems, dungeons and Card-typed helpers, without art-series cards', () => {
    expect(tokenSearchQuery('helper', 'Monarch')).toBe(
      '(t:emblem or t:dungeon or t:card) -layout:art_series (Monarch)',
    )
  })

  it('searches every real card, one row per card', () => {
    expect(tokenSearchQuery('card', 'Lightning Bolt')).toBe(
      'not:token -layout:emblem -layout:art_series unique:cards (Lightning Bolt)',
    )
  })
})

describe('quickPickFor', () => {
  it('maps a quick pick term to the text card it falls back to', () => {
    expect(quickPickFor(' monarch ')?.name).toBe('The Monarch')
    expect(quickPickFor('Day')?.name).toBe('Day // Night')
    expect(quickPickFor('Soldier')).toBeNull()
  })
})

describe('clamps', () => {
  it('cuts text to the engine bound in code points, marking the cut', () => {
    const long = '🐉'.repeat(200)
    const out = clampTokenText(long, PLAY_TOKEN_TEXT_MAX)
    expect(points(out)).toBe(PLAY_TOKEN_TEXT_MAX)
    expect(out?.endsWith('…')).toBe(true)
    expect(clampTokenText('  short  ', PLAY_TOKEN_TEXT_MAX)).toBe('short')
    expect(clampTokenText('   ', PLAY_TOKEN_TEXT_MAX)).toBeNull()
  })

  it('clamps the count to 1..=20', () => {
    expect(clampTokenCount(0)).toBe(1)
    expect(clampTokenCount(99)).toBe(20)
    expect(clampTokenCount('3')).toBe(3)
    expect(clampTokenCount('x')).toBe(1)
  })

  it('dedupes colours into WUBRG order', () => {
    expect(tokenColors(['g', 'W', 'G', 'x'])).toEqual(['W', 'G'])
  })
})

describe('tokenFromCard', () => {
  it('sends no card id for a printing without an image, so it renders as text', () => {
    expect(tokenFromCard(card({ has_image: false }), 1).card_id).toBeNull()
  })

  it('sends an ordinary token printing as it is, with no position', () => {
    expect(tokenFromCard(card(), 2)).toEqual({
      type: 'create_token',
      name: 'Soldier',
      card_id: '0000-uuid',
      type_line: 'Token Creature — Soldier',
      power_toughness: '1/1',
      colors: ['W'],
      x: null,
      y: null,
      count: 2,
    })
  })

  it('keeps a long real name and type line inside the engine bounds', () => {
    const action = tokenFromCard(
      card({
        name: 'Our Market Research Shows That Players Like Really Long Card Names So We Made '.repeat(
          2,
        ),
        type_line: 'Legendary Enchantment Artifact Creature — '.repeat(4),
        power: '1+*'.repeat(4),
        toughness: '2+*'.repeat(4),
      }),
      50,
    )
    expect(points(action.name)).toBeLessThanOrEqual(PLAY_TOKEN_TEXT_MAX)
    expect(points(action.type_line)).toBeLessThanOrEqual(PLAY_TOKEN_TEXT_MAX)
    expect(points(action.power_toughness)).toBeLessThanOrEqual(PLAY_TOKEN_PT_MAX)
    expect(action.count).toBe(20)
  })

  it('copies a double-faced card as its front face, colours from its cost', () => {
    const action = tokenFromCard(
      card({
        name: 'Delver of Secrets // Insectile Aberration',
        type_line: 'Creature — Human Wizard // Creature — Human Insect',
        layout: 'transform',
        colors: [],
        power: '1',
        toughness: '1',
        faces: [
          face({
            name: 'Delver of Secrets',
            mana_cost: '{U}',
            type_line: 'Creature — Human Wizard',
            power: '1',
            toughness: '1',
          }),
          face({
            name: 'Insectile Aberration',
            type_line: 'Creature — Human Insect',
            power: '3',
            toughness: '2',
          }),
        ],
      }),
      1,
    )
    expect(action).toMatchObject({
      name: 'Delver of Secrets',
      type_line: 'Creature — Human Wizard',
      power_toughness: '1/1',
      colors: ['U'],
    })
  })

  it('does not borrow a back face’s P/T for a non-creature front', () => {
    const action = tokenFromCard(
      card({
        name: 'Search for Azcanta // Azcanta, the Sunken Ruin',
        layout: 'transform',
        power: null,
        toughness: null,
        faces: [
          face({ name: 'Search for Azcanta', type_line: 'Legendary Enchantment' }),
          face({ name: 'Azcanta, the Sunken Ruin', type_line: 'Legendary Land' }),
        ],
      }),
      1,
    )
    expect(action.power_toughness).toBeNull()
    expect(action.name).toBe('Search for Azcanta')
  })

  it('keeps both halves of a split card', () => {
    const action = tokenFromCard(
      card({
        name: 'Fire // Ice',
        type_line: 'Instant // Instant',
        layout: 'split',
        power: null,
        toughness: null,
        colors: ['U', 'R'],
        faces: [face({ name: 'Fire' }), face({ name: 'Ice' })],
      }),
      1,
    )
    expect(action).toMatchObject({ name: 'Fire // Ice', type_line: 'Instant // Instant' })
    expect(action.colors).toEqual(['U', 'R'])
  })
})

describe('tokenFromText', () => {
  const fields = { name: 'Treasure', typeLine: 'Token Artifact', powerToughness: '', colors: '' }

  it('needs a name', () => {
    expect(tokenFromText({ ...fields, name: '  ' }, 1)).toBeNull()
  })

  it('clamps every typed field', () => {
    const action = tokenFromText(
      {
        name: 'x'.repeat(100),
        typeLine: 'y'.repeat(300),
        powerToughness: '9'.repeat(40),
        colors: 'ggwq',
      },
      0,
    )!
    expect(points(action.name)).toBe(64)
    expect(points(action.type_line)).toBe(PLAY_TOKEN_TEXT_MAX)
    expect(points(action.power_toughness)).toBe(PLAY_TOKEN_PT_MAX)
    expect(action.colors).toEqual(['W', 'G'])
    expect(action.count).toBe(1)
    expect(action.card_id).toBeNull()
  })
})
