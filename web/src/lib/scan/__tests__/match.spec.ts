import { describe, it, expect } from 'vitest'
import type { Card } from '@/lib/api'
import {
  isUncertain,
  matchIdentity,
  matchPrinting,
  printingRanks,
  showsOtherPrinting,
} from '../match'

function print(
  id: string,
  overrides: Partial<Card> & Pick<Card, 'set_code' | 'collector_number'>,
): Card {
  return {
    id,
    name: 'Lightning Bolt',
    set_name: 'Set',
    rarity: 'common',
    lang: 'en',
    released_at: '2024-01-01',
    mana_cost: null,
    cmc: null,
    type_line: null,
    oracle_text: null,
    power: null,
    toughness: null,
    loyalty: null,
    color_identity: [],
    colors: [],
    layout: 'normal',
    prices: { usd: null, usd_foil: null, usd_etched: null, eur: null, tix: null },
    has_image: false,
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

// Newest-first, mirroring getCardPrintingsByName's ordering.
const prints: Card[] = [
  print('a', { set_code: 'clu', collector_number: '141' }),
  print('b', { set_code: 'neo', collector_number: '133' }),
  print('c', { set_code: 'mh2', collector_number: '0123' }),
  print('d', { set_code: 'neo', collector_number: '412' }),
]

describe('matchPrinting', () => {
  it('returns null for an empty printing list or an empty hint', () => {
    expect(matchPrinting([], { setCode: 'neo' })).toBeNull()
    expect(matchPrinting(prints, {})).toBeNull()
  })

  it('matches set code + collector number exactly, case-insensitively', () => {
    expect(matchPrinting(prints, { setCode: 'NEO', collectorNumber: '133' })?.id).toBe('b')
  })

  it('ignores zero-padding differences in the collector number', () => {
    expect(matchPrinting(prints, { setCode: 'mh2', collectorNumber: '123' })?.id).toBe('c')
  })

  it('falls back to the newest printing in a set when only the set code is known', () => {
    // 'b' precedes 'd' in the newest-first list, so it wins for set neo.
    expect(matchPrinting(prints, { setCode: 'neo' })?.id).toBe('b')
  })

  it('returns null for a collector number with no set (too ambiguous)', () => {
    expect(matchPrinting(prints, { collectorNumber: '133' })).toBeNull()
  })

  it('falls back to the newest printing in the set when the exact number is not found', () => {
    // The set code read cleanly but the number didn't — still better than ignoring the set.
    expect(matchPrinting(prints, { setCode: 'neo', collectorNumber: '999' })?.id).toBe('b')
  })

  it('returns null when the set code matches nothing (fall back to the caller default)', () => {
    expect(matchPrinting(prints, { setCode: 'zzz', collectorNumber: '133' })).toBeNull()
  })

  it('rescues a set code that is one glyph off, keyed to the collector number', () => {
    // OCR read NE0 (zero) for NEO — one confusable glyph, so it still finds neo #133.
    expect(matchPrinting(prints, { setCode: 'NE0', collectorNumber: '133' })?.id).toBe('b')
  })

  it('rescues a one-glyph set code to the newest printing when the number is unreadable', () => {
    expect(matchPrinting(prints, { setCode: 'ne0' })?.id).toBe('b')
  })

  it('does not rescue a set code more than one glyph off', () => {
    expect(matchPrinting(prints, { setCode: 'nxx', collectorNumber: '133' })).toBeNull()
  })

  it('refuses to guess when two of the card’s set codes are equally close', () => {
    const ambiguous: Card[] = [
      print('x', { set_code: 'aaa', collector_number: '1' }),
      print('y', { set_code: 'aab', collector_number: '1' }),
    ]
    // 'aac' is one glyph from both aaa and aab — too ambiguous to auto-pick.
    expect(matchPrinting(ambiguous, { setCode: 'aac' })).toBeNull()
  })

  it('prefers an exact set code over a one-glyph neighbour', () => {
    const both: Card[] = [
      print('near', { set_code: 'net', collector_number: '5' }),
      print('exact', { set_code: 'neo', collector_number: '5' }),
    ]
    expect(matchPrinting(both, { setCode: 'neo' })?.id).toBe('exact')
  })
})

// One set, three treatments of the same card — the shape that made the scanner open on a
// wildly different artwork. They share a release date and a name, so the printings listing
// tiebreaks on the row id: its order carries no information about which one was scanned.
const treatments: Card[] = [
  print('fullart', { set_code: 'tla', collector_number: '312' }),
  print('borderless', { set_code: 'tla', collector_number: '288' }),
  print('normal', { set_code: 'tla', collector_number: '41' }),
]

describe('matchPrinting with a visual ranking', () => {
  it('picks the visually closest treatment over the listing order for a set-only hint', () => {
    // The set code is right, but it cannot say *which* artwork — the fingerprint can.
    const picked = matchPrinting(treatments, { setCode: 'TLA' }, [
      { id: 'normal', distance: 14 },
      { id: 'borderless', distance: 78 },
      { id: 'fullart', distance: 91 },
    ])
    expect(picked?.id).toBe('normal')
  })

  it('picks the visually closest printing when the set line was unreadable', () => {
    // Previously null (the caller then took prints[0] — here the full-art card).
    const picked = matchPrinting(treatments, {}, [
      { id: 'normal', distance: 12 },
      { id: 'fullart', distance: 88 },
    ])
    expect(picked?.id).toBe('normal')
  })

  it('lets the set code choose among printings the fingerprint cannot separate', () => {
    // Same artwork reprinted into another set: near-identical distances, so the OCR'd set
    // line — the only signal that can tell them apart — decides.
    const reprints: Card[] = [
      print('reprint', { set_code: 'clu', collector_number: '141' }),
      print('original', { set_code: 'neo', collector_number: '133' }),
    ]
    const picked = matchPrinting(reprints, { setCode: 'NEO' }, [
      { id: 'reprint', distance: 17 },
      { id: 'original', distance: 21 },
    ])
    expect(picked?.id).toBe('original')
  })

  it('does not let a set code promote a printing the fingerprint clearly ranked worse', () => {
    // A misread set code (or a set holding an unrelated artwork) must not beat the visual
    // verdict — that is the bug this ordering exists to prevent.
    const picked = matchPrinting(
      [...treatments, print('other-set', { set_code: 'clu', collector_number: '9' })],
      { setCode: 'CLU' },
      [
        { id: 'normal', distance: 10 },
        { id: 'other-set', distance: 84 },
      ],
    )
    expect(picked?.id).toBe('normal')
  })

  it('keeps a set code whose printings the scan never ranked', () => {
    // No fingerprint for that printing (an index built before the reprint shipped) is no
    // evidence against it, so the direct read of the card still stands.
    const picked = matchPrinting(prints, { setCode: 'CLU' }, [{ id: 'b', distance: 11 }])
    expect(picked?.id).toBe('a')
  })

  it('still honours an exact set + collector number over the ranking', () => {
    // The collector number is the one OCR signal that separates a set's own treatments, so
    // a clean read of it outranks a fingerprint that merely ranked a sibling first.
    const picked = matchPrinting(treatments, { setCode: 'TLA', collectorNumber: '288' }, [
      { id: 'normal', distance: 18 },
      { id: 'borderless', distance: 24 },
    ])
    expect(picked?.id).toBe('borderless')
  })

  it('keeps the set code when it rejects the collector number', () => {
    // The number and the set code are separate tokens on the strip, and the number is the
    // flakier read. Misread digits that happen to land on a real printing must not cost the
    // set code too — otherwise a same-art reprint from another set wins on a 2-bit lead.
    const reprint = print('clu-reprint', { set_code: 'clu', collector_number: '141' })
    const picked = matchPrinting(
      [...treatments, reprint],
      { setCode: 'TLA', collectorNumber: '312' },
      [
        { id: 'clu-reprint', distance: 10 },
        { id: 'normal', distance: 12 },
        { id: 'fullart', distance: 87 },
      ],
    )
    // #312 is real but visually hopeless, so it's dropped — and the pick stays in TLA.
    expect(picked?.id).toBe('normal')
  })

  it('overrides an exact collector number the fingerprint ranked far worse', () => {
    // A misread digit keys a real-but-wrong treatment. The scanned card cannot look far
    // less like its own reference than like a sibling's, so the ranking wins.
    const picked = matchPrinting(treatments, { setCode: 'TLA', collectorNumber: '312' }, [
      { id: 'normal', distance: 13 },
      { id: 'fullart', distance: 87 },
    ])
    expect(picked?.id).toBe('normal')
  })

  it('settles an exact distance tie by the scan order, not the listing order', () => {
    // Two printings of one artwork tie exactly all the time (they differ only in the set
    // symbol and info line). Breaking that tie by listing position would hand the pick back
    // to the arbitrary row order this module exists to escape, so the scan's own ranking —
    // which the server tiebreaks deterministically — has to win.
    const picked = matchPrinting(treatments, {}, [
      { id: 'normal', distance: 62 },
      { id: 'borderless', distance: 62 },
    ])
    expect(picked?.id).toBe('normal')
  })

  it('honours an exact collector number for a printing the scan never ranked', () => {
    // The exact key only yields to a *demonstrated* visual objection. A printing absent from
    // the ranking (no fingerprint for it yet, or it fell outside the returned top-k) has none
    // — so the direct read of the number stands even though a sibling ranked well.
    const picked = matchPrinting(treatments, { setCode: 'TLA', collectorNumber: '288' }, [
      { id: 'normal', distance: 12 },
      { id: 'fullart', distance: 88 },
    ])
    expect(picked?.id).toBe('borderless')
  })

  it('does not let the set code rescue a printing tens of bits off the best', () => {
    // Pins the tie band from above: it has to stay narrow enough to separate "same art,
    // different set symbol" (a few bits) from "different art" (tens), or the set code
    // quietly regains the power to overrule the fingerprint that this module removed.
    const reprint = print('clu-reprint', { set_code: 'clu', collector_number: '141' })
    const picked = matchPrinting([...treatments, reprint], { setCode: 'TLA' }, [
      { id: 'clu-reprint', distance: 20 },
      { id: 'normal', distance: 52 },
    ])
    expect(picked?.id).toBe('clu-reprint')
  })

  it('ignores ranked cards that are not printings in the list', () => {
    // The scan ranks whole cards, so a different card's printing can outrank every printing
    // of the resolved name; it must not leak into this card's pick.
    const picked = matchPrinting(treatments, {}, [
      { id: 'some-other-card', distance: 3 },
      { id: 'borderless', distance: 30 },
    ])
    expect(picked?.id).toBe('borderless')
  })
})

describe('matchIdentity', () => {
  const stranger = print('stranger', { name: 'Opt', set_code: 'xln', collector_number: '65' })
  const bolt = print('bolt', { set_code: 'm10', collector_number: '146' })
  const matches = (gap: number) => [
    { card: stranger, distance: 70 },
    { card: bolt, distance: 70 + gap },
  ]

  it('takes the closest match without a readable set line', () => {
    expect(matchIdentity([], {})).toBeNull()
    expect(matchIdentity(matches(4), {})?.card.id).toBe('stranger')
  })

  it('lets an exact set and number take the name from a near-tied stranger', () => {
    const hint = { setCode: 'M10', collectorNumber: '146' }
    expect(matchIdentity(matches(4), hint)?.card.id).toBe('bolt')
    expect(matchIdentity(matches(24), hint)?.card.id).toBe('bolt')
  })

  it('refuses it to a far worse candidate — a misread digit', () => {
    const hint = { setCode: 'M10', collectorNumber: '146' }
    expect(matchIdentity(matches(25), hint)?.card.id).toBe('stranger')
  })

  it('never changes the name on a set code or a number alone, or a near-miss code', () => {
    expect(matchIdentity(matches(1), { setCode: 'M10' })?.card.id).toBe('stranger')
    expect(matchIdentity(matches(1), { collectorNumber: '146' })?.card.id).toBe('stranger')
    expect(matchIdentity(matches(1), { setCode: 'MI0', collectorNumber: '146' })?.card.id).toBe(
      'stranger',
    )
  })

  it('does not guess when two candidates carry the same key', () => {
    const twin = print('twin', { name: 'Shock', set_code: 'm10', collector_number: '146' })
    const hint = { setCode: 'M10', collectorNumber: '146' }
    expect(matchIdentity([...matches(2), { card: twin, distance: 73 }], hint)?.card.id).toBe(
      'stranger',
    )
  })
})

describe('showsOtherPrinting', () => {
  const [clu, neo] = prints as [Card, Card, Card, Card]
  const base = { selectedId: 'a', prints, name: 'Lightning Bolt' }
  const ranked = (a: number, b: number) =>
    [
      { card: clu, distance: a },
      { card: neo, distance: b },
    ].sort((x, y) => x.distance - y.distance)

  it('is true when the set line exactly names another printing', () => {
    const hint = { setCode: 'NEO', collectorNumber: '133' }
    expect(showsOtherPrinting({ ...base, hint, matches: ranked(20, 24) })).toBe(true)
  })

  it('is true when the artwork is clearly another one', () => {
    expect(showsOtherPrinting({ ...base, hint: {}, matches: ranked(70, 20) })).toBe(true)
  })

  it('is false for the same printing, a set code alone, or a jittering near-tie', () => {
    const same = { setCode: 'CLU', collectorNumber: '141' }
    expect(showsOtherPrinting({ ...base, hint: same, matches: ranked(24, 20) })).toBe(false)
    expect(showsOtherPrinting({ ...base, hint: { setCode: 'NEO' }, matches: ranked(24, 20) })).toBe(
      false,
    )
    expect(showsOtherPrinting({ ...base, hint: {}, matches: ranked(24, 20) })).toBe(false)
  })

  describe('with the printing on screen missing from the list', () => {
    const opt = print('opt', { name: 'Opt', set_code: 'xln', collector_number: '65' })
    const listed = (last: number) => [
      { card: neo, distance: 50 },
      { card: opt, distance: last },
    ]
    const absent = { ...base, hint: {}, selectedRanked: true }

    it('is true when even the last row is more than a tie behind', () => {
      expect(showsOtherPrinting({ ...absent, matches: listed(67) })).toBe(true)
      expect(showsOtherPrinting({ ...absent, matches: listed(66) })).toBe(false)
    })

    it('is false when that printing may simply not be indexed', () => {
      const unknown = { ...absent, selectedRanked: undefined }
      expect(showsOtherPrinting({ ...unknown, matches: listed(90) })).toBe(false)
    })

    it('does not take a row appended for the set line as the cut-off', () => {
      const hint = { setCode: 'ZZZ', collectorNumber: '9' }
      const matches = [...listed(60), { card: opt, distance: 90 }]
      expect(showsOtherPrinting({ ...absent, hint, matches })).toBe(false)
      expect(showsOtherPrinting({ ...absent, matches })).toBe(true)
    })

    it('still never splits copies when nothing else of the card was ranked', () => {
      expect(showsOtherPrinting({ ...absent, matches: [{ card: opt, distance: 90 }] })).toBe(false)
    })
  })

  it('is false when the fingerprint contradicts the number it read', () => {
    const hint = { setCode: 'NEO', collectorNumber: '133' }
    expect(showsOtherPrinting({ ...base, hint, matches: ranked(20, 80) })).toBe(false)
  })
})

describe('isUncertain', () => {
  const chosen = { card: print('bolt', { set_code: 'm10', collector_number: '146' }), distance: 50 }
  const reprint = { card: print('re', { set_code: 'clu', collector_number: '141' }), distance: 51 }
  const stranger = (distance: number) => ({
    card: print('opt', { name: 'Opt', set_code: 'xln', collector_number: '65' }),
    distance,
  })

  it('needs a lead of six bits over the nearest other name', () => {
    expect(isUncertain([chosen, stranger(55)], chosen, {})).toBe(true)
    expect(isUncertain([chosen, stranger(56)], chosen, {})).toBe(false)
  })

  it('ignores reprints, and is sure when no other card is in the list', () => {
    expect(isUncertain([chosen, reprint], chosen, {})).toBe(false)
    expect(isUncertain([chosen, reprint, stranger(60)], chosen, {})).toBe(false)
  })

  it('trusts a set line that exactly keys the chosen card, not a set code alone', () => {
    const near = [stranger(48), chosen]
    expect(isUncertain(near, chosen, { setCode: 'M10', collectorNumber: '146' })).toBe(false)
    expect(isUncertain(near, chosen, { setCode: 'M10' })).toBe(true)
  })
})

describe('printingRanks', () => {
  const [a, b, c] = prints as [Card, Card, Card, Card]
  const other = print('x', { set_code: 'neo', collector_number: '1', name: 'Shock' })
  const match = (card: Card, distance: number, printing_distance?: number) => ({
    card,
    distance,
    ...(printing_distance === undefined ? {} : { printing_distance }),
  })
  const ids = (matches: ReturnType<typeof match>[]) =>
    printingRanks(matches, 'Lightning Bolt').map((rank) => [rank.id, rank.distance])

  it("orders one card's printings by the plain hashes while they are clear", () => {
    const matches = [match(a, 40, 30), match(other, 41, 1), match(b, 42, 12), match(c, 44, 30)]
    // Equal plain distances keep the scan's order, and other cards are left out.
    expect(ids(matches)).toEqual([
      ['b', 12],
      ['a', 30],
      ['c', 30],
    ])
    const ranks = printingRanks(matches, 'Lightning Bolt')
    expect(matchPrinting(prints, {}, ranks)?.id).toBe('b')
  })

  it("keeps the scan's order when no printing comes close on the plain hashes", () => {
    expect(ids([match(a, 40, 60), match(b, 42, 46)])).toEqual([
      ['a', 40],
      ['b', 42],
    ])
    expect(ids([match(a, 40, 60), match(b, 42, 45)])[0]).toEqual(['b', 45])
  })

  it("keeps the scan's order when any printing has no plain distance", () => {
    expect(ids([match(a, 40), match(b, 42)])).toEqual([
      ['a', 40],
      ['b', 42],
    ])
    expect(ids([match(a, 40), match(b, 42, 3)])[0]).toEqual(['a', 40])
    expect(ids([])).toEqual([])
  })

  it('never decides the name, the doubt, or whether a second copy is another printing', () => {
    // On the plain hashes the stranger is exact and `b` leads `a` by 40 bits.
    const matches = [match(a, 40, 40), match(b, 42, 0), match(other, 60, 0)]
    const chosen = matchIdentity(matches, {})!
    expect(chosen.card.id).toBe('a')
    expect(isUncertain(matches, chosen, {})).toBe(false)
    expect(
      showsOtherPrinting({ selectedId: 'a', prints, hint: {}, matches, name: 'Lightning Bolt' }),
    ).toBe(false)
  })
})
