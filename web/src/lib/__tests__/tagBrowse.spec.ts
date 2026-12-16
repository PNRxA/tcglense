import { describe, expect, it } from 'vitest'
import { tagBrowsePath } from '@/lib/api'
import {
  DEFAULT_TAG_BROWSE_SORT,
  TAG_BROWSE_PAGE_SIZE,
  countLabel,
  tagBrowsePagePath,
  tagBrowseParams,
  tagBrowseTitle,
  tagKindFor,
  totalLabel,
} from '@/lib/tagBrowse'

describe('the tag browser', () => {
  it('lives at one URL per vocabulary', () => {
    expect(tagBrowsePagePath('mtg', 'function')).toBe('/stats/mtg/tags/function')
    expect(tagBrowsePagePath('mtg', 'art')).toBe('/stats/mtg/tags/art')
    expect(tagKindFor('function')).toBe('oracle')
    expect(tagKindFor('art')).toBe('art')
    expect(tagBrowseTitle('art')).toBe('Browse art tags')
  })

  it('words counts in the kind’s own unit', () => {
    expect(countLabel('function', 1)).toBe('1 card')
    expect(countLabel('function', 1234)).toBe('1,234 cards')
    expect(countLabel('art', 2)).toBe('2 artworks')
    expect(totalLabel('function', 4612)).toBe('4,612 function tags')
    expect(totalLabel('art', 1)).toBe('1 art tag')
  })

  it('always sends a known sort and dir, so the endpoint answers browse mode, never a 422', () => {
    expect(DEFAULT_TAG_BROWSE_SORT).toBe('count-desc')
    expect(tagBrowseParams('name-asc', 3, '  rem ')).toEqual({
      sort: 'name',
      dir: 'asc',
      page: 3,
      pageSize: TAG_BROWSE_PAGE_SIZE,
      q: 'rem',
    })
    expect(tagBrowseParams('bogus', 0, '')).toEqual({
      sort: 'count',
      dir: 'desc',
      page: 1,
      pageSize: TAG_BROWSE_PAGE_SIZE,
    })
    expect(tagBrowsePath('oracle', 'mtg', tagBrowseParams('count-asc', 2, ''))).toBe(
      '/api/games/mtg/oracle-tags?sort=count&dir=asc&page=2&page_size=60',
    )
    expect(tagBrowsePath('art', 'mtg', tagBrowseParams('name-desc', 1, 'sq'))).toBe(
      '/api/games/mtg/art-tags?sort=name&dir=desc&page=1&page_size=60&q=sq',
    )
  })
})
