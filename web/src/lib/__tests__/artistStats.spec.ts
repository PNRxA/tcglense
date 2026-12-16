import { describe, expect, it } from 'vitest'
import { artistStatsApiPath } from '@/lib/api'
import {
  artTagCardsQuery,
  artTagsBrowsePath,
  artistCardsQuery,
  artistSortQuery,
  artistStatsPath,
  cardSearchLink,
  coCreditNote,
  countOf,
  formatLift,
  formatShare,
  leaderboardSummary,
  parseArtistSort,
  yearSpan,
} from '@/lib/artistStats'

describe('artist stats paths and URL state', () => {
  it('builds the page and API paths', () => {
    expect(artistStatsPath('mtg')).toBe('/stats/mtg/artists')
    expect(artTagsBrowsePath('mtg')).toBe('/stats/mtg/tags/art')
    expect(artistStatsApiPath('mtg', 'illustrations')).toBe(
      '/api/games/mtg/stats/artists?sort=illustrations',
    )
  })

  it('reads the ordering from the URL, defaulting anything unknown', () => {
    expect(parseArtistSort({})).toBe('printings')
    expect(parseArtistSort({ sort: 'illustrations' })).toBe('illustrations')
    expect(parseArtistSort({ sort: ['illustrations', 'printings'] })).toBe('illustrations')
    expect(parseArtistSort({ sort: 'name' })).toBe('printings')
  })

  it('writes the default as the bare URL and keeps other keys', () => {
    expect(artistSortQuery('printings', { sort: 'illustrations', card: 'x' })).toEqual({
      card: 'x',
    })
    expect(artistSortQuery('illustrations', { card: 'x' })).toEqual({
      card: 'x',
      sort: 'illustrations',
    })
  })
})

describe('artist stats search links', () => {
  it('searches an artist by the a: filter, quoting a name with spaces', () => {
    expect(artistCardsQuery('Rebecca Guay')).toBe('a:"Rebecca Guay"')
    expect(artistCardsQuery('Kev')).toBe('a:Kev')
    // An apostrophe or ampersand needs no special handling inside the quotes.
    expect(artistCardsQuery("Jo O'Neil")).toBe('a:"Jo O\'Neil"')
  })

  it('searches the longest quote-free run of a name holding a quote', () => {
    // The search's quoting can't carry a `"`; a substring of the credit still matches it.
    expect(artistCardsQuery('Dan "Danger" Frazier')).toBe('a:Frazier')
    expect(artistCardsQuery('"The Brothers" Hildebrandt')).toBe('a:"The Brothers"')
  })

  it('searches an art tag by its slug and links into the card browse', () => {
    expect(artTagCardsQuery('storm-cloud')).toBe('art:storm-cloud')
    expect(cardSearchLink('mtg', 'art:forest')).toEqual({
      path: '/cards/mtg/cards',
      query: { q: 'art:forest' },
    })
  })
})

describe('artist stats wording', () => {
  it('spans the active years', () => {
    expect(yearSpan(1994, 2010)).toBe('1994–2010')
    expect(yearSpan(2005, 2005)).toBe('2005')
    expect(yearSpan(null, null)).toBe('—')
  })

  it('formats shares and lifts', () => {
    expect(formatShare(0.4567)).toBe('46%')
    expect(formatShare(0.0432)).toBe('4.3%')
    expect(formatShare(0.0004)).toBe('<0.1%')
    expect(formatShare(0)).toBe('0.0%')
    expect(formatLift(2.345)).toBe('2.3×')
    expect(formatLift(14.6)).toBe('15×')
  })

  it('rounds to one decimal before picking the format', () => {
    expect(formatShare(0.0996)).toBe('10%')
    expect(formatShare(0.0994)).toBe('9.9%')
    expect(formatShare(0.00096)).toBe('0.1%')
    expect(formatShare(0.0004)).toBe('<0.1%')
    expect(formatLift(9.96)).toBe('10×')
    expect(formatLift(9.94)).toBe('9.9×')
  })

  it('counts with a singular for one', () => {
    expect(countOf(1, 'printing')).toBe('1 printing')
    expect(countOf(0, 'printing')).toBe('0 printings')
    expect(countOf(1200, 'artwork')).toBe(`${(1200).toLocaleString()} artworks`)
  })

  it('says how much of the leaderboard is shown, truthfully at every size', () => {
    expect(leaderboardSummary(0, 0, 0)).toBe('')
    expect(leaderboardSummary(1, 1, 1)).toBe('1 artist credited.')
    expect(leaderboardSummary(7, 7, 7)).toBe('All 7 artists, ranked.')
    expect(leaderboardSummary(20, 100, 3000)).toBe(
      `The top 20 of ${(3000).toLocaleString()} artists (100 with “Show more”).`,
    )
    expect(leaderboardSummary(100, 100, 3000)).toBe(
      `The top 100 of ${(3000).toLocaleString()} artists.`,
    )
    expect(leaderboardSummary(20, 40, 40)).toBe('The top 20 of 40 artists (40 with “Show more”).')
  })

  it('words the co-credit note for none, one and many', () => {
    expect(coCreditNote(0)).toBe('No printing is co-credited')
    expect(coCreditNote(1)).toBe('1 co-credited printing counts for each of its artists')
    expect(coCreditNote(3)).toBe('3 co-credited printings count for each of their artists')
  })
})
