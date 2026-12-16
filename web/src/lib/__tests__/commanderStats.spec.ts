import { describe, expect, it } from 'vitest'
import type { CommanderIdentity } from '@/lib/api'
import {
  bannedNote,
  bracketTagLabel,
  commanderStatsPath,
  cumulative,
  groupByColours,
  identityKey,
  identityLabel,
  identityName,
  identityPips,
  plural,
  rankLabel,
  shareOf,
  totalByYear,
  undatedNote,
} from '@/lib/commanderStats'

const row = (identity: string[], byYear: number[]): CommanderIdentity => ({
  identity,
  count: byYear.reduce((a, b) => a + b, 0),
  banned: 0,
  by_year: byYear,
  undated: 0,
  popular: [],
  unranked: 0,
})

describe('commander landscape helpers', () => {
  it('builds the canonical page path', () => {
    expect(commanderStatsPath('mtg')).toBe('/stats/mtg/commander')
    expect(commanderStatsPath('a b')).toBe('/stats/a%20b/commander')
  })

  it('names and spells every identity, colourless included', () => {
    expect(identityKey([])).toBe('C')
    expect(identityKey(['W', 'U'])).toBe('WU')
    expect(identityName([])).toBe('Colourless')
    expect(identityName(['B', 'G'])).toBe('Golgari')
    expect(identityName(['U', 'B', 'R', 'G'])).toBe('Glint-Eye')
    expect(identityName(['W', 'U', 'B', 'R', 'G'])).toBe('Five-colour')
    expect(identityPips([])).toBe('{C}')
    expect(identityPips(['W', 'U'])).toBe('{W}{U}')
    expect(identityLabel(['W', 'U'])).toBe('Azorius (white, blue)')
    expect(identityLabel(['R'])).toBe('Red')
  })

  it('names all 32 identities the server can send', () => {
    const colours = ['W', 'U', 'B', 'R', 'G']
    for (let mask = 0; mask < 32; mask++) {
      const letters = colours.filter((_, bit) => mask & (1 << bit))
      expect(identityName(letters)).not.toBe(identityKey(letters))
    }
  })

  it('groups rows by colour count in the server order, dropping empty groups', () => {
    const groups = groupByColours([
      row([], [1]),
      row(['W'], [1]),
      row(['W', 'U'], [1]),
      row(['W', 'U', 'B', 'R', 'G'], [1]),
    ])
    expect(groups.map((g) => g.label)).toEqual([
      'Colourless & mono-coloured',
      'Two colours',
      'Four & five colours',
    ])
    expect(groups[0]!.rows.map((r) => identityKey(r.identity))).toEqual(['C', 'W'])
  })

  it('folds the year series', () => {
    expect(cumulative([1, 0, 2])).toEqual([1, 1, 3])
    expect(cumulative([])).toEqual([])
    expect(totalByYear([row(['W'], [1, 0, 2]), row(['U'], [0, 3, 1])], 3)).toEqual([1, 3, 3])
    expect(totalByYear([], 2)).toEqual([0, 0])
  })

  it('formats shares, tags, ranks and counts', () => {
    expect(shareOf(5, 10)).toBe('50%')
    expect(shareOf(0, 0)).toBe('0%')
    expect(bracketTagLabel('C')).toBe('Casual (C)')
    expect(bracketTagLabel('R')).toBe('Ruthless (R)')
    expect(bracketTagLabel('S')).toBe('S')
    expect(bracketTagLabel(null)).toBe('Untagged')
    expect(rankLabel(1204)).toBe('#1,204')
    expect(plural(1, 'combo')).toBe('1 combo')
    expect(plural(2500, 'combo')).toBe('2,500 combos')
  })

  it('agrees the verb with the count in the banned and undated notes', () => {
    expect(bannedNote(1)).toBe('Also 1 card that could lead but is banned in Commander')
    expect(bannedNote(3)).toBe('Also 3 cards that could lead but are banned in Commander')
    expect(undatedNote(1)).toBe("1 commander with no known printing date isn't charted.")
    expect(undatedNote(2)).toBe("2 commanders with no known printing date aren't charted.")
  })
})
