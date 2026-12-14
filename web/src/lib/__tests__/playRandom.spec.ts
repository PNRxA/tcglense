import { describe, expect, it } from 'vitest'
import {
  PLAY_DICE_PRESETS,
  PLAY_HAND_RANDOM,
  PLAY_RANDOM_CANDIDATES_MAX,
  cardTypeBuckets,
  clampRoll,
  isPubliclyReadable,
  diceLabel,
  handRandomItems,
  handRandomMax,
  liveRandomEntries,
  maxLogId,
  rollAction,
} from '@/lib/playTable'
import type { PlayCardView, PlayLogEntry } from '@/lib/api/play'

// The client never draws a result — these pin what it *asks* for (never something the engine
// refuses) and the fold that decides which outcome lines are news to announce.

function card(id: number, typeLine: string | null, over: Partial<PlayCardView> = {}): PlayCardView {
  const face = (name: string, type: string) => ({
    name,
    mana_cost: null,
    type_line: type,
    oracle_text: null,
    power: null,
    toughness: null,
    loyalty: null,
  })
  return {
    id,
    def:
      typeLine === null
        ? null
        : {
            card_id: `c${id}`,
            game: 'mtg',
            name: `Card ${id}`,
            faces: [face(`Card ${id}`, typeLine)],
            back_image: false,
            has_image: false,
            colors: [],
            cmc: 1,
            is_commander: false,
            is_token: false,
            is_companion: false,
            is_sideboard: false,
          },
    owner: 1,
    controller: 1,
    zone: 'graveyard',
    tapped: false,
    face_down: false,
    face_index: 0,
    revealed: false,
    shown_to: [],
    counters: {},
    x: 0,
    y: 0,
    attached_to: null,
    power_toughness: null,
    visible_to: null,
    commander_casts: 0,
    ...over,
  }
}

function entry(id: number, kind: PlayLogEntry['kind'], text = `line ${id}`): PlayLogEntry {
  return { id, at: '2026-01-01T00:00:00Z', kind, seat: 1, text }
}

describe('dice', () => {
  it('clamps a custom roll into the engine bounds', () => {
    expect(clampRoll(3, 6)).toEqual({ count: 3, sides: 6 })
    expect(clampRoll(0, 1)).toEqual({ count: 1, sides: 2 })
    expect(clampRoll(99, 5000)).toEqual({ count: 20, sides: 1000 })
    expect(clampRoll('4', '8')).toEqual({ count: 4, sides: 8 })
    expect(clampRoll('', 'abc')).toEqual({ count: 1, sides: 6 })
    expect(clampRoll(2.6, 6.4)).toEqual({ count: 3, sides: 6 })
  })

  it('omits count for a single die, so the quick dice send what they always sent', () => {
    expect(rollAction(20)).toEqual({ type: 'roll', sides: 20 })
    expect(rollAction(6, 1)).toEqual({ type: 'roll', sides: 6 })
    expect(rollAction(6, 3)).toEqual({ type: 'roll', sides: 6, count: 3 })
    expect(rollAction(5000, 50)).toEqual({ type: 'roll', sides: 1000, count: 20 })
  })

  it('labels rolls the way the log does', () => {
    expect(diceLabel(1, 6)).toBe('d6')
    expect(diceLabel(3, 6)).toBe('3d6')
    expect(PLAY_DICE_PRESETS.map((p) => diceLabel(p.count, p.sides))).toEqual([
      'd3',
      'd7',
      'd100',
      '2d6',
      '3d6',
    ])
  })
})

describe('hand at random', () => {
  it('offers discard, exile and reveal in that order', () => {
    expect(PLAY_HAND_RANDOM.map((item) => item.outcome)).toEqual(['discard', 'exile', 'reveal'])
    expect(PLAY_HAND_RANDOM.map((item) => item.label)).toEqual([
      'Discard at random…',
      'Exile at random…',
      'Reveal at random…',
    ])
  })

  it('caps the count at the hand and at the engine limit', () => {
    expect(handRandomMax(0)).toBe(0)
    expect(handRandomMax(3)).toBe(3)
    expect(handRandomMax(25)).toBe(20)
  })

  it('offers nothing for an empty hand, and no reveal over an all-revealed one', () => {
    const outcomes = (hand: Pick<PlayCardView, 'revealed'>[]) =>
      handRandomItems(hand).map((item) => item.outcome)
    expect(outcomes([])).toEqual([])
    expect(outcomes([{ revealed: false }])).toEqual(['discard', 'exile', 'reveal'])
    // Partly revealed: a reveal can still make something public (the pick is the whole hand).
    expect(outcomes([{ revealed: true }, { revealed: false }])).toEqual([
      'discard',
      'exile',
      'reveal',
    ])
    // All revealed: the server refuses the reveal as a no-op, so it is not offered.
    expect(outcomes([{ revealed: true }, { revealed: true }])).toEqual(['discard', 'exile'])
  })
})

describe('cardTypeBuckets', () => {
  it('counts a multi-type card in each of its types, in a fixed order', () => {
    const buckets = cardTypeBuckets([
      card(1, 'Artifact Creature — Golem'),
      card(2, 'Instant'),
      card(3, 'Legendary Creature — Elf Druid'),
      card(4, 'Basic Land — Forest'),
    ])
    expect(buckets).toEqual([
      { type: 'Creature', ids: [1, 3] },
      { type: 'Instant', ids: [2] },
      { type: 'Land', ids: [4] },
      { type: 'Artifact', ids: [1] },
    ])
  })

  it("reads a double-faced card's front face, and never a subtype after the dash", () => {
    const dfc = card(1, 'Sorcery')
    dfc.def!.faces.push({ ...dfc.def!.faces[0]!, name: 'Back', type_line: 'Land' })
    // Shown on its back face in the pile: still its front's type.
    dfc.face_index = 1
    const kindred = card(2, 'Kindred Enchantment — Creature')
    expect(cardTypeBuckets([dfc, kindred])).toEqual([
      { type: 'Sorcery', ids: [1] },
      { type: 'Enchantment', ids: [2] },
    ])
  })

  it('skips cards the table cannot see', () => {
    expect(
      cardTypeBuckets([card(1, null), card(2, 'Creature', { face_down: true }), card(3, '')]),
    ).toEqual([])
  })

  it('never buckets a face-down exiled card, even one this viewer may look at', () => {
    // The looker receives the card *with* its definition — readable to it, not to the table —
    // so it is neither a candidate nor counted; the engine would refuse it by name.
    const looked = card(2, 'Creature', { zone: 'exile', face_down: true, visible_to: 1 })
    const back = card(3, null, { zone: 'exile', face_down: true, visible_to: 2 })
    const up = card(1, 'Creature — Bear', { zone: 'exile' })
    expect(isPubliclyReadable(looked)).toBe(false)
    expect(isPubliclyReadable(back)).toBe(false)
    expect(isPubliclyReadable(up)).toBe(true)
    expect(cardTypeBuckets([up, looked, back])).toEqual([{ type: 'Creature', ids: [1] }])
  })

  it('leaves out a type with more candidates than the engine accepts', () => {
    const many = Array.from({ length: PLAY_RANDOM_CANDIDATES_MAX + 1 }, (_, i) =>
      card(i + 1, 'Creature'),
    )
    many.push(card(999, 'Instant'))
    expect(cardTypeBuckets(many).map((b) => b.type)).toEqual(['Instant'])
  })
})

describe('liveRandomEntries', () => {
  it('returns only random lines past the watermark, and moves it to the newest id', () => {
    const out = liveRandomEntries(5, [entry(4, 'random'), entry(6, 'action'), entry(7, 'random')])
    expect(out.fresh.map((e) => e.id)).toEqual([7])
    expect(out.watermark).toBe(7)
  })

  it('ignores every non-random kind', () => {
    const out = liveRandomEntries(0, [entry(1, 'action'), entry(2, 'chat'), entry(3, 'system')])
    expect(out.fresh).toEqual([])
    expect(out.watermark).toBe(3)
  })

  it('never moves the watermark backwards', () => {
    expect(liveRandomEntries(10, []).watermark).toBe(10)
    expect(maxLogId([])).toBe(0)
    expect(maxLogId([entry(3, 'chat'), entry(9, 'random')])).toBe(9)
  })
})
