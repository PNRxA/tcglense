import { describe, expect, it } from 'vitest'
import type { Card, DraftCardView } from '@/lib/api'
import {
  assistantDraftSentence,
  cmcGroupOf,
  colorGroupOf,
  draftContextFromQuery,
  draftProgressLabel,
  draftRoomLabel,
  draftTableProblem,
  groupPicks,
  isDraftable,
  packsPerCopy,
  splitByDeck,
} from '@/lib/draft'

function view(name: string, over: Partial<Card> = {}, foil = false): DraftCardView {
  return {
    card: {
      id: name.toLowerCase().replace(/\W+/g, '-'),
      name,
      colors: [],
      cmc: 0,
      type_line: 'Creature',
      ...over,
    } as Card,
    foil,
  }
}

describe('draftTableProblem', () => {
  it('accepts every table the pack opener can deal', () => {
    expect(draftTableProblem(8, 3)).toBeNull()
    expect(draftTableProblem(2, 1)).toBeNull()
    expect(draftTableProblem(6, 6)).toBeNull() // exactly 36
  })

  it('names the opener ceiling when players × packs is over it', () => {
    const problem = draftTableProblem(8, 5)
    expect(problem).toContain('40 packs')
    expect(problem).toContain('36')
  })

  it('applies the whole-copies rule once the packs per copy are known', () => {
    // A 24-pack box: 24 packs is one box, 30 is two (48), past the opener's 36.
    expect(draftTableProblem(8, 3, 24)).toBeNull()
    expect(draftTableProblem(6, 5, 24)).toMatch(/opening 2 of this product \(48 packs/)
    // A 36-pack box and a single booster deal any table under the plain bound.
    expect(draftTableProblem(6, 6, 36)).toBeNull()
    expect(draftTableProblem(8, 4, 1)).toBeNull()
    // Unknown (still loading): only the plain half.
    expect(draftTableProblem(6, 5, null)).toBeNull()
  })

  it('refuses seats and packs outside the server bounds', () => {
    expect(draftTableProblem(1, 3)).toMatch(/2 to 8 players/)
    expect(draftTableProblem(9, 1)).toMatch(/2 to 8 players/)
    expect(draftTableProblem(4, 0)).toMatch(/1 to 6 packs/)
    expect(draftTableProblem(4, 2.5)).toMatch(/1 to 6 packs/)
  })
})

describe('isDraftable', () => {
  it('needs at least one booster, every one draft-style', () => {
    expect(isDraftable([{ booster_code: 'play', quantity: 1 }])).toBe(true)
    expect(
      isDraftable([
        { booster_code: 'draft', quantity: 24 },
        { booster_code: 'default', quantity: 12 },
      ]),
    ).toBe(true)
    expect(
      isDraftable([
        { booster_code: 'play', quantity: 1 },
        { booster_code: 'collector', quantity: 1 },
      ]),
    ).toBe(false)
    expect(isDraftable([])).toBe(false)
    expect(isDraftable(null)).toBe(false)
  })

  it('leaves out a product whose one copy is past the opener bound (a case of boxes)', () => {
    expect(isDraftable([{ booster_code: 'play', quantity: 36 }])).toBe(true)
    expect(isDraftable([{ booster_code: 'play', quantity: 216 }])).toBe(false)
    expect(packsPerCopy([{ quantity: 24 }, { quantity: 12 }])).toBe(36)
    expect(packsPerCopy(null)).toBeNull()
  })
})

describe('draftProgressLabel', () => {
  it('reads the round and the pick within it', () => {
    const progress = { round: 2, packs_per_player: 3, pick_in_round: 5, status: 'drafting' }
    expect(draftProgressLabel(progress)).toBe('Pack 2 of 3 · pick 5')
    expect(draftProgressLabel({ ...progress, status: 'complete' })).toBe('Draft complete')
  })
})

describe('grouping picks', () => {
  const picks = [
    view('Lightning Bolt', { colors: ['R'], cmc: 1, type_line: 'Instant' }),
    view('Counterspell', { colors: ['U'], cmc: 2, type_line: 'Instant' }),
    view('Boros Charm', { colors: ['R', 'W'], cmc: 2, type_line: 'Instant' }),
    view('Mind Stone', { colors: [], cmc: 2, type_line: 'Artifact' }),
    view('Evolving Wilds', { colors: [], cmc: 0, type_line: 'Land' }),
    view('Shivan Dragon', { colors: ['R'], cmc: 6, type_line: 'Creature — Dragon' }, true),
    view('Goblin Guide', { colors: ['R'], cmc: 1, type_line: 'Creature — Goblin' }),
  ]

  it('puts a card in one colour group: land, multi, colourless or its colour', () => {
    expect(colorGroupOf(picks[0]!.card)).toBe('R')
    expect(colorGroupOf(picks[2]!.card)).toBe('multi')
    expect(colorGroupOf(picks[3]!.card)).toBe('colorless')
    expect(colorGroupOf(picks[4]!.card)).toBe('land')
  })

  it('buckets mana value as 0–1, 2…5, 6+ with lands apart', () => {
    expect(cmcGroupOf(picks[0]!.card)).toBe('1')
    expect(cmcGroupOf(picks[5]!.card)).toBe('6')
    expect(cmcGroupOf(picks[4]!.card)).toBe('land')
    expect(cmcGroupOf({ cmc: null, type_line: 'Instant' })).toBe('1')
  })

  it('orders colour groups WUBRG, multi, colourless, lands — empty ones dropped', () => {
    const groups = groupPicks(picks, 'color')
    expect(groups.map((g) => g.label)).toEqual([
      'Blue',
      'Red',
      'Multicolour',
      'Colourless',
      'Lands',
    ])
    // Inside a group: mana value, then name; each card keeps its position in the picks.
    expect(groups[1]!.cards.map((c) => [c.view.card.name, c.index])).toEqual([
      ['Goblin Guide', 6],
      ['Lightning Bolt', 0],
      ['Shivan Dragon', 5],
    ])
  })

  it('groups by curve with counts that add up to the pool', () => {
    const groups = groupPicks(picks, 'cmc')
    expect(groups.map((g) => [g.label, g.cards.length])).toEqual([
      ['0–1', 2],
      ['2', 3],
      ['6+', 1],
      ['Lands', 1],
    ])
    expect(groups.reduce((sum, g) => sum + g.cards.length, 0)).toBe(picks.length)
  })

  it('splits a pool by the auto-build positions, everything sideboard without one', () => {
    const split = splitByDeck(picks, { main: [0, 5] })
    expect(split.main.map((v) => v.card.name)).toEqual(['Lightning Bolt', 'Shivan Dragon'])
    expect(split.sideboard).toHaveLength(5)
    expect(splitByDeck(picks, null).sideboard).toHaveLength(7)
  })
})

describe('the assistant sentence', () => {
  it('names the room, the bot and the draft', () => {
    expect(assistantDraftSentence({ code: 'abc234', draftId: 12, botSeat: 3 })).toBe(
      "Join my play room ABC234 and load Bot 3's deck from draft 12.",
    )
  })

  it('leaves the code to follow before a room exists', () => {
    expect(assistantDraftSentence({ draftId: 12, botSeat: 1 })).toBe(
      "Join the play room I open next and load Bot 1's deck from draft 12.",
    )
  })

  it('reads the draft context off a room URL, defaulting the bot to 1', () => {
    expect(draftContextFromQuery({ draft: '12', bot: '4' })).toEqual({ draftId: 12, botSeat: 4 })
    expect(draftContextFromQuery({ draft: '12' })).toEqual({ draftId: 12, botSeat: 1 })
    expect(draftContextFromQuery({ draft: '12', bot: '9' })).toEqual({ draftId: 12, botSeat: 1 })
    expect(draftContextFromQuery({ draft: '12', bot: '0' })).toEqual({ draftId: 12, botSeat: 1 })
    expect(draftContextFromQuery({ draft: 'x' })).toBeNull()
    expect(draftContextFromQuery({ draft: '-3' })).toBeNull()
    expect(draftContextFromQuery({})).toBeNull()
  })
})

describe('draftRoomLabel', () => {
  it("fits the play room's 60-character label cap", () => {
    expect(draftRoomLabel('Bloomburrow Play Booster')).toBe('Bloomburrow Play Booster draft')
    const long = draftRoomLabel('x'.repeat(80))
    expect([...long]).toHaveLength(60)
    expect(long.endsWith('…')).toBe(true)
  })
})
