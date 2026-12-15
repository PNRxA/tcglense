import { describe, expect, it } from 'vitest'
import type { TradeMatches, TradeSide, TradeSideTotals, TradeSuggestion } from '@/lib/api'
import {
  handleName,
  noSuggestionMessage,
  noSuggestionReason,
  parseTradeHandle,
  parseTradeMode,
  tradeBothWaysNote,
  tradeCappedNote,
  tradeErrorKind,
  tradeLineContext,
  tradeLinePrice,
  tradePath,
  tradeSideLine,
  tradeTruncatedNote,
  tradeVerdict,
} from '../trade'

// A stand-in for the currency store's `formatUsd`: dollars as-is, unpriced as null.
const usd = (raw: string | null | undefined) => (raw == null ? null : `$${raw}`)

function totals(over: Partial<TradeSideTotals> = {}): TradeSideTotals {
  return {
    lines: 3,
    copies: 5,
    value_usd: '12.34',
    unpriced_lines: 0,
    unpriced_copies: 0,
    truncated: false,
    ...over,
  }
}

function side(over: Partial<TradeSide> = {}, t: Partial<TradeSideTotals> = {}): TradeSide {
  return { available: true, data: [], totals: totals(t), ...over }
}

function suggestion(over: Partial<TradeSuggestion> = {}): TradeSuggestion {
  const pick = { data: [], copies: 1, total_usd: '10.00', capped: false }
  return {
    receive: pick,
    give: { ...pick, total_usd: '9.50' },
    difference_usd: '0.50',
    favours: 'you',
    balanced: true,
    tolerance_usd: '1.00',
    resolution_cents: 1,
    ...over,
  }
}

function matches(over: Partial<TradeMatches> = {}): TradeMatches {
  return {
    handle: 'alice-0001',
    mode: 'card',
    receive: side(),
    give: side(),
    suggestion: null,
    both_ways_left_out: 0,
    ...over,
  }
}

describe('parseTradeHandle', () => {
  it('takes a bare handle, with or without an @', () => {
    expect(parseTradeHandle('alice-0001')).toBe('alice-0001')
    expect(parseTradeHandle('  @Ada_Lovelace-0420 ')).toBe('Ada_Lovelace-0420')
  })

  it('reads the handle out of a public profile, collection or wish-list link', () => {
    expect(parseTradeHandle('https://tcglense.com/u/alice-0001')).toBe('alice-0001')
    expect(parseTradeHandle('https://tcglense.com/u/alice-0001/mtg/cards?q=x')).toBe('alice-0001')
    expect(parseTradeHandle('/u/bob_9-0042/wishlist/mtg')).toBe('bob_9-0042')
  })

  it("refuses what the API's handle grammar refuses", () => {
    for (const bad of [
      '',
      'alice',
      'alice-1', // unpadded tag
      'alice-00001', // over-padded
      'alice-0000', // out of range
      'al-0001', // username too short
      '_alice-0001',
      'alice_-0001',
      'al__ice-0001',
      'ali ce-0001',
      'https://tcglense.com/cards/mtg',
    ]) {
      expect(parseTradeHandle(bad)).toBeNull()
    }
  })
})

describe('URL state', () => {
  it('names the friend in the path and only a non-default mode in the query', () => {
    expect(tradePath('mtg')).toBe('/wishlist/mtg/trade')
    expect(tradePath('mtg', 'alice-0001')).toBe('/wishlist/mtg/trade/alice-0001')
    expect(parseTradeMode({ mode: 'printing' })).toBe('printing')
    expect(parseTradeMode({ mode: 'nope' })).toBe('card')
    expect(parseTradeMode({})).toBe('card')
  })

  it('shows the username part of a handle', () => {
    expect(handleName('alice-0001')).toBe('alice')
  })

  it('maps the API errors to their explanations', () => {
    expect(tradeErrorKind(404)).toBe('not_found')
    expect(tradeErrorKind(422)).toBe('self')
    expect(tradeErrorKind(500)).toBe('failed')
    expect(tradeErrorKind(undefined)).toBe('failed')
  })
})

describe('tradeSideLine', () => {
  it('names the copies and the value', () => {
    expect(tradeSideLine(totals(), usd)).toBe('5 copies · $12.34')
    expect(tradeSideLine(totals({ copies: 1 }), usd)).toBe('1 copy · $12.34')
  })

  it('reads the value as a floor beside unpriced copies, and never says $0', () => {
    expect(tradeSideLine(totals({ unpriced_lines: 1, unpriced_copies: 2 }), usd)).toBe(
      '5 copies · at least $12.34 · 2 copies unpriced',
    )
    expect(
      tradeSideLine(totals({ value_usd: null, unpriced_lines: 3, unpriced_copies: 5 }), usd),
    ).toBe('5 copies · 5 copies unpriced')
  })

  it('notes a truncated list only when it was cut', () => {
    expect(tradeTruncatedNote(totals(), 3)).toBeNull()
    expect(tradeTruncatedNote(totals({ lines: 612, truncated: true }), 500)).toBe(
      'Showing the first 500 of 612 lines — the totals cover them all.',
    )
  })
})

describe('rows', () => {
  it('says who holds and who wants, per direction', () => {
    const line = { held: 3, wanted: 2 }
    expect(tradeLineContext(line, 'receive', 'alice', 'printing')).toBe(
      'alice holds 3 · you want 2',
    )
    expect(tradeLineContext(line, 'give', 'alice', 'printing')).toBe('You hold 3 · alice wants 2')
  })

  it('words a card-mode want as spanning every printing, not this row’s', () => {
    const line = { held: 1, wanted: 4 }
    expect(tradeLineContext(line, 'receive', 'alice', 'card')).toBe(
      'alice holds 1 · you want 4 of any printing',
    )
    expect(tradeLineContext(line, 'give', 'alice', 'card')).toBe(
      'You hold 1 · alice wants 4 of any printing',
    )
  })

  it('prices a row, with the unit price only for several copies', () => {
    expect(tradeLinePrice({ quantity: 1, unit_usd: '2.00', total_usd: '2.00' }, usd)).toEqual({
      total: '$2.00',
      unit: null,
      priced: true,
    })
    expect(tradeLinePrice({ quantity: 3, unit_usd: '2.00', total_usd: '6.00' }, usd)).toEqual({
      total: '$6.00',
      unit: '$2.00 each',
      priced: true,
    })
    expect(tradeLinePrice({ quantity: 3, unit_usd: null, total_usd: null }, usd)).toEqual({
      total: 'Unpriced',
      unit: null,
      priced: false,
    })
  })
})

describe('tradeVerdict', () => {
  it('words a balanced trade and whom it favours', () => {
    expect(tradeVerdict(suggestion(), usd, 'alice')).toEqual({
      tone: 'success',
      title: 'Balanced',
      detail: '$0.50 apart in your favour — within $1.00.',
    })
    expect(tradeVerdict(suggestion({ favours: 'them' }), usd, 'alice').detail).toBe(
      '$0.50 apart in alice’s favour — within $1.00.',
    )
  })

  it('words an even trade', () => {
    const v = tradeVerdict(suggestion({ favours: 'even', difference_usd: '0.00' }), usd, 'alice')
    expect(v.title).toBe('Even trade')
    expect(v.tone).toBe('success')
  })

  it('owns up when nothing balances', () => {
    const v = tradeVerdict(
      suggestion({ balanced: false, difference_usd: '14.00', favours: 'them' }),
      usd,
      'alice',
    )
    expect(v.tone).toBe('warning')
    expect(v.title).toBe('Closest we could find')
    expect(v.detail).toBe(
      '$14.00 apart in alice’s favour — nothing on offer balances it more closely.',
    )
  })

  it('claims only what was weighed when a side was capped or prices were rounded', () => {
    const unbalanced = { balanced: false, difference_usd: '14.00', favours: 'them' as const }
    const weighed = 'nothing we weighed balances it more closely.'
    const capped = suggestion(unbalanced)
    capped.receive = { ...capped.receive, capped: true }
    expect(tradeVerdict(capped, usd, 'alice').detail).toContain(weighed)
    const rounded = suggestion({ ...unbalanced, resolution_cents: 4 })
    expect(tradeVerdict(rounded, usd, 'alice').detail).toContain(weighed)
  })

  it('notes a capped side', () => {
    expect(tradeCappedNote(suggestion())).toBeNull()
    const capped = suggestion()
    capped.give = { ...capped.give, capped: true }
    expect(tradeCappedNote(capped)).toContain('on your side')
    capped.receive = { ...capped.receive, capped: true }
    expect(tradeCappedNote(capped)).toContain('on each side')
  })
})

describe('noSuggestionReason', () => {
  it('blames a private wish list first — nothing was read, not nothing matched', () => {
    const m = matches({ give: side({ available: false }, { lines: 0, copies: 0 }) })
    expect(noSuggestionReason(m)).toBe('wishlist_private')
    expect(noSuggestionMessage('wishlist_private', 'alice')).toContain('isn’t public')
  })

  it('tells which way nothing matched', () => {
    const none = { lines: 0, copies: 0, value_usd: null }
    expect(noSuggestionReason(matches({ receive: side({}, none), give: side({}, none) }))).toBe(
      'no_matches',
    )
    expect(noSuggestionReason(matches({ receive: side({}, none) }))).toBe('nothing_to_receive')
    expect(noSuggestionReason(matches({ give: side({}, none) }))).toBe('nothing_to_give')
  })

  it('falls back to prices when both sides matched', () => {
    expect(noSuggestionReason(matches())).toBe('unpriced')
    expect(noSuggestionMessage('unpriced', 'alice')).toContain('no priced copies')
  })

  it('blames cards matching both ways when some were set aside', () => {
    expect(noSuggestionReason(matches({ both_ways_left_out: 2 }))).toBe('both_ways')
    expect(noSuggestionMessage('both_ways', 'alice')).toContain('both want and both hold')
    // A side with no match at all is still the more specific reason.
    const none = { lines: 0, copies: 0, value_usd: null }
    expect(noSuggestionReason(matches({ give: side({}, none), both_ways_left_out: 0 }))).toBe(
      'nothing_to_give',
    )
  })
})

describe('tradeBothWaysNote', () => {
  it('counts the cards left out in the mode’s own unit', () => {
    expect(tradeBothWaysNote(matches())).toBeNull()
    expect(tradeBothWaysNote(matches({ both_ways_left_out: 1 }))).toBe(
      '1 card you both want and both hold was left out — swapping it back and forth trades nothing.',
    )
    expect(tradeBothWaysNote(matches({ mode: 'printing', both_ways_left_out: 3 }))).toBe(
      '3 printings you both want and both hold were left out — swapping them back and forth trades nothing.',
    )
  })
})
