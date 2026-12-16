import { describe, expect, it } from 'vitest'
import type { AlmanacFunctionTags } from '@/lib/api'
import {
  biggestTagMove,
  functionTagHeadline,
  tagBucketGrid,
  tagShareSeries,
  tagTrendCaption,
  tagYearSpan,
} from '@/lib/almanacFunctionTags'
import { method } from './almanacFixtures'

// The function-tags page's view model.

describe('function tags', () => {
  const tags: AlmanacFunctionTags = {
    method,
    available: true,
    total_tags: 4612,
    cards: 200,
    tagged_cards: 150,
    top: [],
    partial_year: 2022,
    years: [
      { year: 2020, cards: 100 },
      { year: 2021, cards: 50 },
      { year: 2022, cards: 50 },
    ],
    rarities: [
      { key: 'common', cards: 100 },
      { key: 'mythic', cards: 0 },
    ],
    types: [{ key: 'Creature', cards: 80 }],
    trends: [
      {
        slug: 'removal',
        label: 'removal',
        cards: 30,
        by_year: [
          { year: 2020, cards: 10, share: 0.1 },
          { year: 2021, cards: 6, share: 0.12 },
          { year: 2022, cards: 25, share: 0.5 },
        ],
        by_rarity: [
          { key: 'common', cards: 20, share: 0.2 },
          { key: 'mythic', cards: 0, share: 0 },
        ],
        by_type: [{ key: 'Creature', cards: 8, share: 0.1 }],
      },
      {
        slug: 'ramp',
        label: 'ramp',
        cards: 20,
        by_year: [
          { year: 2020, cards: 5, share: 0.05 },
          { year: 2021, cards: 10, share: 0.2 },
          { year: 2022, cards: 0, share: 0 },
        ],
        by_rarity: [
          { key: 'common', cards: 10, share: 0.1 },
          { key: 'mythic', cards: 0, share: 0 },
        ],
        by_type: [{ key: 'Creature', cards: 0, share: 0 }],
      },
    ],
  }

  it('heads the page with the vocabulary and the tagged share', () => {
    expect(functionTagHeadline(tags)).toBe('4,612 function tags · 75% of cards carry at least one')
  })

  it('charts each top tag’s share of new cards, a year with none a gap', () => {
    const span = tagYearSpan({ ...tags, years: [tags.years[0]!, tags.years[2]!] })
    expect(span).toEqual([2020, 2021, 2022])
    expect(tagShareSeries([2019, 2020], tags)[0]).toEqual({
      key: 'removal',
      label: 'Removal',
      values: [null, 0.1],
    })
  })

  it('names the biggest mover between complete years, never the partial one', () => {
    expect(biggestTagMove(tags)).toMatchObject({ slug: 'ramp', first: 2020, last: 2021 })
    expect(tagTrendCaption(tags)).toBe(
      'Of the top tags, ramp moved most from 2020 to 2021: it grew from 5% to 20% of new cards.',
    )
    const oneYear = { ...tags, years: [tags.years[0]!, tags.years[2]!] }
    expect(tagTrendCaption(oneYear)).toBe('In 2020, removal was on 10% of new cards.')
  })

  it('grids the top tags by bucket, a bucket with no cards a gap', () => {
    const grid = tagBucketGrid(tags, 'rarity', (slug) => `/search/${slug}`)
    expect(grid.columns.map((c) => c.label)).toEqual(['Common', 'Mythic'])
    expect(grid.rows[0]!.cells.map((c) => c.share)).toEqual([0.2, null])
    expect(grid.rows[0]!.cells[0]!.label).toBe('Removal: 20% of common cards (20 of 100)')
    expect(grid.rows[0]!.to).toBe('/search/removal')
    expect(grid.footer.cells).toEqual(['100', '0'])
    const types = tagBucketGrid(tags, 'type', (slug) => slug)
    expect(types.columns[0]!.label).toBe('Creature')
  })
})
