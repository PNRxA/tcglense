import { describe, expect, it } from 'vitest'
import {
  COPY_TYPE_LINE,
  DEFAULT_SLIP_LIMITS,
  charCount,
  cleanLine,
  cleanText,
  hasOnlyShortSymbols,
  stripDisplay,
  copyOfMax,
  customSlipFromDraft,
  emptySlipDraft,
  isSlipDraftValid,
  slipDraftIssues,
  switchSlipMode,
  type SlipDraft,
  slipArtExactQuery,
  slipArtFromCard,
  slipArtPrinting,
  slipArtQuery,
} from '@/lib/printerSlips'
import { makeCard } from '@/test/fixtures'

const LIMITS = DEFAULT_SLIP_LIMITS

function draft(fields: Partial<SlipDraft> = {}): SlipDraft {
  return { ...emptySlipDraft(), ...fields }
}

describe('slipDraftIssues', () => {
  it('needs a name, and says so per quick start', () => {
    expect(slipDraftIssues(draft(), LIMITS).name).toBe('Give the token a name.')
    expect(slipDraftIssues(draft({ name: '   ' }), LIMITS).name).toBeDefined()
    expect(slipDraftIssues(emptySlipDraft('copy'), LIMITS).name).toBe(
      'Enter the card this token copies.',
    )
    expect(isSlipDraftValid(slipDraftIssues(draft({ name: 'Beast' }), LIMITS))).toBe(true)
  })

  it('wants power and toughness both or neither', () => {
    expect(slipDraftIssues(draft({ name: 'Beast', power: '3' }), LIMITS).pt).toMatch(/toughness/)
    expect(slipDraftIssues(draft({ name: 'Beast', toughness: '3' }), LIMITS).pt).toMatch(/power/)
    expect(slipDraftIssues(draft({ name: 'Beast', power: '3', toughness: '3' }), LIMITS).pt).toBe(
      undefined,
    )
    // Blank-but-spaces counts as empty (the server trims).
    expect(slipDraftIssues(draft({ name: 'Beast', power: ' ', toughness: '' }), LIMITS).pt).toBe(
      undefined,
    )
  })

  it('refuses spaces inside power or toughness, and over-long stats', () => {
    const spaced = draft({ name: 'X', power: '1 2', toughness: '3' })
    expect(slipDraftIssues(spaced, LIMITS).pt).toMatch(/spaces/)
    const long = draft({ name: 'X', power: '12345', toughness: '1' })
    expect(slipDraftIssues(long, LIMITS).pt).toMatch(/4 characters/)
    // `*`, `X`, `1+*` are fine.
    const odd = draft({ name: 'X', power: '1+*', toughness: 'X' })
    expect(slipDraftIssues(odd, LIMITS).pt).toBeUndefined()
  })

  it('bounds the name, type line and text by characters, not UTF-16 units', () => {
    expect(slipDraftIssues(draft({ name: 'a'.repeat(61) }), LIMITS).name).toMatch(/60/)
    expect(slipDraftIssues(draft({ name: '🐻'.repeat(60) }), LIMITS).name).toBeUndefined()
    expect(
      slipDraftIssues(draft({ name: 'X', typeLine: 'a'.repeat(61) }), LIMITS).typeLine,
    ).toBeDefined()
    expect(slipDraftIssues(draft({ name: 'X', text: 'a'.repeat(501) }), LIMITS).text).toBeDefined()
    // Blank lines and line-end spaces don't count (the server drops them).
    const padded = draft({ name: 'X', text: `${'a'.repeat(500)}\n\n   ` })
    expect(slipDraftIssues(padded, LIMITS).text).toBeUndefined()
  })
})

describe('customSlipFromDraft', () => {
  it('is null while the draft is invalid', () => {
    expect(customSlipFromDraft(draft(), LIMITS)).toBeNull()
    expect(customSlipFromDraft(draft({ name: 'Beast', power: '3' }), LIMITS)).toBeNull()
  })

  it('trims and omits blank optionals (a P/T token)', () => {
    const slip = customSlipFromDraft(
      draft({
        name: '  Beast ',
        typeLine: ' Token Creature — Beast ',
        power: '3',
        toughness: ' 3',
        text: '  Trample  \r\n\r\n  ',
      }),
      LIMITS,
    )
    expect(slip).toEqual({
      name: 'Beast',
      type_line: 'Token Creature — Beast',
      power: '3',
      toughness: '3',
      text: 'Trample',
    })
    expect(customSlipFromDraft(draft({ name: 'Treasure', typeLine: '  ' }), LIMITS)).toEqual({
      name: 'Treasure',
    })
  })

  it('names a copy "Copy of …" with the suggested type line', () => {
    const copy = { ...emptySlipDraft('copy'), copyOf: ' Sol Ring ', text: '{T}: Add {C}{C}.' }
    expect(customSlipFromDraft(copy, LIMITS)).toEqual({
      name: 'Copy of Sol Ring',
      type_line: COPY_TYPE_LINE,
      text: '{T}: Add {C}{C}.',
    })
  })

  it('keeps paragraphs, one per line', () => {
    const slip = customSlipFromDraft(draft({ name: 'X', text: 'Flying\n\n  Vigilance ' }), LIMITS)
    expect(slip?.text).toBe('Flying\nVigilance')
  })
})

describe('the art', () => {
  const art = slipArtFromCard(
    'mtg',
    makeCard('card-1', { name: 'Beast', set_code: 'm11', set_name: 'Magic 2011' }),
  )

  it('goes out as the card it is taken from, and is absent otherwise', () => {
    expect(customSlipFromDraft(draft({ name: 'Beast', art }), LIMITS)).toEqual({
      name: 'Beast',
      art: { game: 'mtg', card_id: 'card-1' },
    })
    expect(customSlipFromDraft(draft({ name: 'Beast' }), LIMITS)).not.toHaveProperty('art')
    expect(slipArtPrinting({ ...art, collectorNumber: '174' })).toBe('M11 #174 · Magic 2011')
  })

  it('stays when the quick start is switched, both ways', () => {
    const copy = switchSlipMode(draft({ name: 'Beast', art }), 'copy')
    expect(copy.art).toEqual(art)
    expect(switchSlipMode(copy, 'pt').art).toEqual(art)
  })

  it('is searched by name, one hit per artwork, and by the exact name', () => {
    expect(slipArtQuery(' Sol  Ring ')).toBe('"Sol" "Ring" unique:art')
    expect(slipArtExactQuery(' Sol Ring ')).toBe('!"Sol Ring" unique:art')
    expect(slipArtExactQuery(' ')).toBeNull()
  })

  it.each([
    [
      'Circle of Protection: Red',
      '"Circle" "of" "Protection:" "Red"',
      '"Circle of Protection: Red"',
    ],
    [
      'B.F.M. (Big Furry Monster)',
      '"B.F.M." "(Big" "Furry" "Monster)"',
      '"B.F.M. (Big Furry Monster)"',
    ],
    ['Fact or Fiction', '"Fact" "or" "Fiction"', '"Fact or Fiction"'],
    ['Who // What', '"Who" "//" "What"', '"Who // What"'],
    ['Akroma’s Will', `"Akroma's" "Will"`, `"Akroma's Will"`],
    ['Henzie "Toolbox" Torre', '"Henzie" "Toolbox" "Torre"', '"Henzie \\"Toolbox\\" Torre"'],
    ['“Ach! Hans, Run!”', '"Ach! Hans, Run!"', '"\\"Ach! Hans, Run!\\""'],
    // Half typed.
    ['Henzie "Tool', '"Henzie" "\\"Tool"', '"Henzie \\"Tool"'],
    ['Circle of Protection:', '"Circle" "of" "Protection:"', '"Circle of Protection:"'],
  ])('takes %s for a name', (term, words, exact) => {
    expect(slipArtQuery(term)).toBe(`${words} unique:art`)
    expect(slipArtExactQuery(term)).toBe(`!${exact} unique:art`)
  })

  it.each([
    'art:squirrel',
    'beast -t:land',
    'pow>=3',
    'o:"draw a card"',
    '(t:elf or t:goblin) c=g',
    '!beast',
    'beast -giant',
    '/^beast/',
  ])('sends the search %s as typed', (search) => {
    expect(slipArtQuery(` ${search} `)).toBe(`(${search}) unique:art`)
    expect(slipArtExactQuery(search)).toBeNull()
  })
})

describe('switchSlipMode', () => {
  it('suggests the Token type line for a copy and drops it again if untouched', () => {
    const copy = switchSlipMode(draft({ name: 'Beast' }), 'copy')
    expect(copy.mode).toBe('copy')
    expect(copy.typeLine).toBe(COPY_TYPE_LINE)
    expect(copy.name).toBe('Beast')
    expect(switchSlipMode(copy, 'pt').typeLine).toBe('')
  })

  it('never overwrites a typed type line', () => {
    const typed = draft({ typeLine: 'Token Creature — Beast' })
    expect(switchSlipMode(typed, 'copy').typeLine).toBe('Token Creature — Beast')
    const copy = { ...emptySlipDraft('copy'), typeLine: 'Token Artifact' }
    expect(switchSlipMode(copy, 'pt').typeLine).toBe('Token Artifact')
  })

  it('bounds the copied card so the whole name fits', () => {
    expect(copyOfMax(LIMITS)).toBe(60 - 'Copy of '.length)
    const copy = { ...emptySlipDraft('copy'), copyOf: 'a'.repeat(copyOfMax(LIMITS)) }
    expect(customSlipFromDraft(copy, LIMITS)?.name).toHaveLength(60)
  })
})

describe('the server’s cleaning, mirrored', () => {
  it('drops control and bidi characters before judging a field', () => {
    expect(stripDisplay('a\u200eb\u0007c\u202e\u2066d')).toBe('abcd')
    // A name of nothing but marks is no name (the server 422s it as empty).
    expect(slipDraftIssues(draft({ name: '\u200e\u200f' }), LIMITS).name).toBeDefined()
    expect(customSlipFromDraft(draft({ name: '\u200eBeast\u2069' }), LIMITS)).toEqual({
      name: 'Beast',
    })
  })

  it('turns tabs into spaces and collapses runs of spaces in each line', () => {
    expect(cleanLine('  Token\tCreature   —  Beast ')).toBe('Token Creature — Beast')
    // Any Unicode whitespace, a no-break space too (but not U+FEFF, which isn't whitespace).
    expect(cleanLine('Big\u00a0\u00a0Beast\u3000')).toBe('Big Beast')
    expect(cleanLine('a\ufeffb')).toBe('a\ufeffb')
    expect(cleanText('Flying\t\tvigilance\r\n\r\n  Trample  ')).toBe('Flying vigilance\nTrample')
    const slip = customSlipFromDraft(
      draft({ name: 'Big\t Beast', typeLine: 'Token\tCreature' }),
      LIMITS,
    )
    expect(slip).toEqual({ name: 'Big Beast', type_line: 'Token Creature' })
  })

  it('refuses whitespace inside power or toughness, a tab included', () => {
    expect(slipDraftIssues(draft({ name: 'X', power: '1\t2', toughness: '1' }), LIMITS).pt).toMatch(
      /spaces/,
    )
    // Stripped marks around a stat are fine; a stat of only marks is no stat.
    expect(
      customSlipFromDraft(draft({ name: 'X', power: '\u200e3', toughness: '3' }), LIMITS),
    ).toEqual({ name: 'X', power: '3', toughness: '3' })
    expect(
      slipDraftIssues(draft({ name: 'X', power: '\u200e', toughness: '3' }), LIMITS).pt,
    ).toMatch(/power/)
  })

  it('counts the cleaned text against the limit, so padding never blocks a print', () => {
    const text = `${'a'.repeat(250)}\n\n\n${' '.repeat(300)}\n${'b'.repeat(249)}`
    expect(charCount(cleanText(text))).toBe(500)
    expect(slipDraftIssues(draft({ name: 'X', text }), LIMITS).text).toBeUndefined()
    expect(slipDraftIssues(draft({ name: 'X', text: `${text}b` }), LIMITS).text).toMatch(/500/)
  })

  it('wants every {…} to be a short symbol', () => {
    for (const ok of ['{T}: Add {C}{C}.', '{2/W}', '{W/U/P}', 'no braces', '{X}{X}{R}']) {
      expect(hasOnlyShortSymbols(ok)).toBe(true)
    }
    for (const bad of ['{}', '{TAPPED}', '{2 W}', 'Pay {T}{   }']) {
      expect(hasOnlyShortSymbols(bad)).toBe(false)
    }
    expect(slipDraftIssues(draft({ name: 'X', text: '{TAPPED}: draw' }), LIMITS).text).toBe(
      'Symbols in braces are short, like {T} or {2/W}.',
    )
    expect(customSlipFromDraft(draft({ name: 'X', text: '{}' }), LIMITS)).toBeNull()
  })
})
