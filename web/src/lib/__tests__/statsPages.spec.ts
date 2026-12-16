import { describe, expect, it } from 'vitest'
import { STATS_HUB_PATH, STATS_PAGES, statsPage, statsPagePath, statsPath } from '@/lib/statsPages'
import router from '@/router'

describe('stats paths', () => {
  it('puts the hub at /stats and each game under it', () => {
    expect(STATS_HUB_PATH).toBe('/stats')
    expect(statsPath('mtg')).toBe('/stats/mtg')
    expect(statsPagePath('mtg', 'records')).toBe('/stats/mtg/records')
  })

  it('encodes the game segment', () => {
    expect(statsPath('a/b')).toBe('/stats/a%2Fb')
  })
})

describe('STATS_PAGES', () => {
  it('lists the pages in landing order', () => {
    expect(STATS_PAGES.map((page) => [page.key, page.title, page.to('mtg')])).toEqual([
      ['timeline', 'Magic over time', '/stats/mtg/timeline'],
      ['records', 'Records', '/stats/mtg/records'],
      ['color-pie', 'Colour pie in practice', '/stats/mtg/color-pie'],
      ['function-tags', 'Function tags', '/stats/mtg/function-tags'],
      ['tags', 'Browse tags', '/stats/mtg/tags/function'],
      ['reprints', 'Reprint watch', '/stats/mtg/reprints'],
      ['artists', 'Artists & art', '/stats/mtg/artists'],
      ['precons', 'Preconstructed decks', '/stats/mtg/precons'],
      ['commander', 'Commander landscape', '/stats/mtg/commander'],
    ])
  })

  it('gives every page a unique key and a one-line description', () => {
    const keys = STATS_PAGES.map((page) => page.key)
    expect(new Set(keys).size).toBe(keys.length)
    expect(STATS_PAGES.every((page) => page.description.length > 0)).toBe(true)
  })

  it('routes every page to its own public view, never the game landing', () => {
    const routed = STATS_PAGES.map((page) => {
      const resolved = router.resolve(page.to('mtg'))
      return [page.key, resolved.name, resolved.params.game, resolved.meta.requiresAuth === true]
    })
    expect(routed).toEqual([
      ['timeline', 'stats-timeline', 'mtg', false],
      ['records', 'stats-records', 'mtg', false],
      ['color-pie', 'stats-color-pie', 'mtg', false],
      ['function-tags', 'stats-function-tags', 'mtg', false],
      ['tags', 'stats-tags-function', 'mtg', false],
      ['reprints', 'stats-reprints', 'mtg', false],
      ['artists', 'stats-artists', 'mtg', false],
      ['precons', 'stats-precons', 'mtg', false],
      ['commander', 'commander-stats', 'mtg', false],
    ])
  })
})

describe('the tag browser routes', () => {
  it('serves exactly the two vocabularies, each its own kind', () => {
    const fn = router.resolve('/stats/mtg/tags/function')
    const art = router.resolve('/stats/mtg/tags/art')
    expect([fn.name, art.name]).toEqual(['stats-tags-function', 'stats-tags-art'])
    expect(router.resolve('/stats/mtg/tags/nope').name).toBe('not-found')
  })
})

describe('statsPage', () => {
  it('finds a page by key and refuses an unknown one', () => {
    expect(statsPage('records').title).toBe('Records')
    expect(() => statsPage('nope')).toThrow('no stats page `nope`')
  })
})
