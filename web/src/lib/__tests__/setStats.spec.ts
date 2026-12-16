import { describe, expect, it } from 'vitest'
import type { SetStats } from '@/lib/api'
import { fullStats } from './fixtures/setStats'
import {
  artistQuery,
  formatShare,
  hasStats,
  keywordQuery,
  pricedShare,
  reprintSegments,
  statBars,
  statLabel,
  statSections,
} from '@/lib/setStats'

describe('setStats', () => {
  it('labels every stat, including the set-only land bucket', () => {
    expect(statLabel('color', 'multicolor')).toBe('Multicolour')
    expect(statLabel('color', 'land')).toBe('Land')
    expect(statLabel('rarity', 'unknown')).toBe('Unknown rarity')
    expect(statLabel('rarity', 'mythic')).toBe('Mythic')
    expect(statLabel('card_type', 'Creature')).toBe('Creature')
  })

  it('dresses bars with shares of the named denominator and token fills', () => {
    const colors = statBars('color', fullStats.colors, fullStats.cards)
    expect(colors.map((b) => b.share)).toEqual([3 / 8, 2 / 8, 1 / 8, 2 / 8])
    // Mana colours reuse the breakdown's swatch; land takes a token class instead.
    expect(colors[0]!.fillColor).toMatch(/^var\(--mana-/)
    expect(colors[3]!.fillColor).toBeNull()
    expect(colors[3]!.fillEdge).toBeNull()
    expect(colors[3]!.fillClass).toBe('bg-muted-foreground')
    const rarities = statBars('rarity', fullStats.rarities, fullStats.printings)
    expect(rarities.map((b) => b.fillClass)).toEqual([
      'bg-muted-foreground',
      'bg-rarity-rare',
      'bg-primary',
    ])
    expect(rarities.every((b) => b.fillColor === null)).toBe(true)
    expect(statBars('card_type', [{ key: 'Land', count: 1 }], 0)[0]!.share).toBe(0)
  })

  it('formats shares without claiming a false zero', () => {
    expect(formatShare(0.456)).toBe('46%')
    expect(formatShare(0)).toBe('0%')
    expect(formatShare(0.001)).toBe('<1%')
    expect(formatShare(1)).toBe('100%')
    expect(formatShare(0.9986)).toBe('>99%')
  })

  it('splits new vs reprint over the cards and drops empty segments', () => {
    const segments = reprintSegments({ new_cards: 3, reprints: 1, unknown: 0 })
    expect(segments.map((s) => [s.key, s.share])).toEqual([
      ['new', 0.75],
      ['reprint', 0.25],
    ])
  })

  it('hides the sections a set has nothing to say in', () => {
    expect(statSections(fullStats)).toEqual({
      colors: true,
      rarities: true,
      curve: true,
      types: true,
      keywords: true,
      artists: true,
      reprints: true,
      cost: true,
      concentration: true,
    })
    const bare: SetStats = {
      ...fullStats,
      mana_curve: [],
      curve_cards: 0,
      average_mana_value: null,
      keywords: [],
      keyword_count: 0,
      reprints: null,
      artists: [],
      artist_count: 0,
      cost: null,
    }
    expect(statSections(bare)).toMatchObject({
      curve: false,
      keywords: false,
      artists: false,
      reprints: false,
      cost: false,
      concentration: false,
    })
    expect(
      statSections({ ...fullStats, cost: { ...fullStats.cost!, top_share: null } }),
    ).toMatchObject({ cost: true, concentration: false })
    expect(hasStats(fullStats)).toBe(true)
    expect(hasStats({ ...fullStats, printings: 0 })).toBe(false)
    expect(hasStats(undefined)).toBe(false)
  })

  it('builds the set-grid searches for a keyword and an artist', () => {
    expect(keywordQuery('First strike')).toBe('kw:"First strike"')
    expect(artistQuery('Rebecca Guay')).toBe('a:"Rebecca Guay"')
    expect(pricedShare(fullStats.cost!)).toBe(0.9)
  })
})
