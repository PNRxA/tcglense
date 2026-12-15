import { describe, expect, it } from 'vitest'
import {
  MAX_CARD_COUNTERS,
  MAX_PLAYER_COUNTERS,
  canAddCardCounter,
  canAddPlayerCounter,
  cardHasMarks,
  commanderTax,
  counterNameFits,
  missingSuggestions,
  normalizeCounterName,
  playerCounterRows,
  seatMarkers,
} from '@/lib/playCounters'

// The client half of the engine's counter bounds (`api/src/play/engine/players.rs`
// `player_counter_name`): a name the UI sends must be one the engine keeps under the same key,
// or "+" on a row would start a second counter instead of stepping the first.

describe('normalizeCounterName', () => {
  it('trims, collapses whitespace and lowercases, as the engine stores it', () => {
    expect(normalizeCounterName('  Lore   Counters ')).toBe('lore counters')
    expect(normalizeCounterName('POISON')).toBe('poison')
  })

  it('refuses an empty name, one past 24 characters, and control characters', () => {
    expect(normalizeCounterName('   ')).toBeNull()
    expect(normalizeCounterName('x'.repeat(24))).toBe('x'.repeat(24))
    expect(normalizeCounterName('x'.repeat(25))).toBeNull()
    expect(normalizeCounterName('a\u0007b')).toBeNull()
  })

  it('refuses a name past 48 UTF-8 bytes even within 24 characters', () => {
    // Four-byte characters: 12 are 48 bytes, 13 are past the engine's byte bound.
    expect(normalizeCounterName('\u{1f600}'.repeat(12))).toBe('\u{1f600}'.repeat(12))
    expect(normalizeCounterName('\u{1f600}'.repeat(13))).toBeNull()
    expect(normalizeCounterName('\u{1f600}'.repeat(24))).toBeNull()
    // Two-byte characters fill both bounds at once; three-byte ones hit the byte bound first.
    expect(normalizeCounterName('\u00e9'.repeat(24))).toBe('\u00e9'.repeat(24))
    expect(normalizeCounterName('\u4e00'.repeat(16))).toBe('\u4e00'.repeat(16))
    expect(normalizeCounterName('\u4e00'.repeat(17))).toBeNull()
  })
})

describe('card counter names and the per-card cap', () => {
  // The engine's `counter_name_fits` and `MAX_CARD_COUNTERS` (`api/src/play/types.rs`): a name
  // new on a card is held to the player counters' bounds, but never normalised.
  it("checks a new card counter's name by the same bounds, keeping its case", () => {
    expect(counterNameFits('+1/+1')).toBe(true)
    expect(counterNameFits('Lore')).toBe(true)
    expect(counterNameFits('x'.repeat(24))).toBe(true)
    expect(counterNameFits('x'.repeat(25))).toBe(false)
    expect(counterNameFits('')).toBe(false)
    expect(counterNameFits('a\tb')).toBe(false)
    expect(counterNameFits('a\u0085b')).toBe(false)
    expect(counterNameFits('\u{1f600}'.repeat(12))).toBe(true)
    expect(counterNameFits('\u{1f600}'.repeat(13))).toBe(false)
  })

  it('stops offering a new name at twelve on a card; a name it carries still moves', () => {
    expect(MAX_CARD_COUNTERS).toBe(12)
    const eleven = Object.fromEntries(
      Array.from({ length: MAX_CARD_COUNTERS - 1 }, (_, i) => [`c${i}`, 1]),
    )
    expect(canAddCardCounter({ counters: eleven })).toBe(true)
    expect(canAddCardCounter({ counters: eleven }, '+1/+1')).toBe(true)
    const full = { counters: { ...eleven, last: 1 } }
    expect(canAddCardCounter(full)).toBe(false)
    expect(canAddCardCounter(full, '+1/+1')).toBe(false)
    expect(canAddCardCounter(full, 'last')).toBe(true)
  })
})

describe('player counter rows and the cap', () => {
  it('orders poison first, then the suggestions, then the rest by name; zero is gone', () => {
    const rows = playerCounterRows({ counters: { zeal: 1, energy: 2, poison: 1, rad: 0 } })
    expect(rows.map((row) => row.name)).toEqual(['poison', 'energy', 'zeal'])
    expect(rows[2]!.label).toBe('Zeal')
  })

  it('stops offering a new counter at twelve', () => {
    const eleven = Object.fromEntries(
      Array.from({ length: MAX_PLAYER_COUNTERS - 1 }, (_, i) => [`c${i}`, 1]),
    )
    expect(canAddPlayerCounter({ counters: eleven })).toBe(true)
    expect(canAddPlayerCounter({ counters: { ...eleven, last: 1 } })).toBe(false)
  })

  it('suggests only what the seat is not tracking yet', () => {
    expect(missingSuggestions({ counters: { poison: 2 } })).not.toContain('poison')
    expect(missingSuggestions({ counters: {} })).toContain('ring')
  })
})

describe('seatMarkers and card marks', () => {
  it('lists poison, designations, flags, then counters, and can leave the counters out', () => {
    const seat = { id: 2, counters: { poison: 1 }, flags: ['citys_blessing' as const] }
    const table = { monarch: 2, initiative: 2, day_night: null }
    expect(seatMarkers(seat, table).map((m) => m.key)).toEqual([
      'c:poison',
      'd:monarch',
      'd:initiative',
      'f:citys_blessing',
    ])
    expect(seatMarkers(seat, table, { counters: false }).map((m) => m.key)).not.toContain(
      'c:poison',
    )
  })

  it('reads a commander’s tax and whether a card carries anything', () => {
    expect(commanderTax({ commander_casts: 3 })).toBe(6)
    expect(cardHasMarks({ counters: {}, commander_casts: 0 })).toBe(false)
    expect(cardHasMarks({ counters: { time: 1 }, commander_casts: 0 })).toBe(true)
    expect(cardHasMarks({ counters: {}, commander_casts: 1 })).toBe(true)
    // A face-down exiled card never marks its pile, whatever stale data it carries.
    const faceDown = { zone: 'exile' as const, face_down: true }
    expect(cardHasMarks({ ...faceDown, counters: { time: 1 }, commander_casts: 1 })).toBe(false)
    expect(
      cardHasMarks({ ...faceDown, face_down: false, counters: { time: 1 }, commander_casts: 0 }),
    ).toBe(true)
  })
})
