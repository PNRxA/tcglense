import { describe, expect, it } from 'vitest'
import type { Game } from '@/lib/api'
import { HeartPulse, Layers, Swords, Trophy, Wrench } from '@lucide/vue'
import {
  NAV,
  activeNavLink,
  allNavItems,
  groupWarmTargets,
  itemWarmTargets,
  landingTabs,
  publicNavItems,
  resolveGroup,
  resolveItem,
  type NavGroup,
  type NavItem,
} from '@/lib/nav'
import router from '@/router'

// The nav registry is the app's IA written down once, so what's worth testing is the two ways
// it can lie: a destination that doesn't exist, and a destination that quietly disappeared.
// Both are checked against something outside the table — the REAL router, and an explicit list
// of what the hand-written navs carried before the consolidation — because a snapshot of the
// table against itself would rubber-stamp either mistake.

const game = (id: string, name: string): Game => ({
  id,
  name,
  publisher: 'Test Publisher',
  data_source: 'Test Source',
})

// Two games: MTG (which has tools) and one that has none, so the per-game expansion is
// exercised in both directions.
const GAMES: readonly Game[] = [game('mtg', 'Magic: The Gathering'), game('pkm', 'Pokémon')]

function itemById(id: string): NavItem {
  const item = allNavItems().find((entry) => entry.id === id)
  if (!item) throw new Error(`no nav item with id "${id}"`)
  return item
}

const warmTargets = (id: string): string[] => itemWarmTargets(resolveItem(itemById(id), GAMES))

function groupById(id: string): NavGroup {
  const group = NAV.flatMap((root) => (root.kind === 'menu' ? root.groups : [])).find(
    (entry) => entry.id === id,
  )
  if (!group) throw new Error(`no nav group with id "${id}"`)
  return group
}

describe('NAV destinations', () => {
  it('points every landing and per-game link at a real route', () => {
    for (const item of allNavItems()) {
      // The landing too, even where the menus show per-game rows instead: the footer links it
      // and it is every item's fallback row while the games query is unresolved.
      for (const to of [item.landing, ...itemWarmTargets(resolveItem(item, GAMES))]) {
        // The catch-all is `name: 'not-found'` (router/index.ts) — a typo'd path resolves to
        // it rather than throwing, so that is what this has to assert against.
        expect(router.resolve(to).name, `${item.id} → ${to}`).not.toBe('not-found')
      }
    }
  })

  // Deliberately an explicit list, not a snapshot: a snapshot of the table against itself
  // would happily record a deletion as the new truth, which is the exact failure mode
  // (Decks, Alerts and the Keyword glossary each reaching some navs and not others) the
  // registry exists to end.
  const PRE_REGISTRY_LANDINGS = [
    '/cards',
    '/sealed',
    '/keywords',
    '/collection',
    '/decks',
    '/wishlist',
    '/scan',
    '/tools',
    '/docs',
  ]

  it('still carries every landing the hand-written navs did', () => {
    const landings = allNavItems().map((item) => item.landing)
    for (const landing of PRE_REGISTRY_LANDINGS) expect(landings).toContain(landing)
  })

  it('leaves /alerts out of the registry', () => {
    // The one deliberate removal in the consolidation (nav-decision §3): /alerts is
    // account-scoped notification *settings*, so it lives in UserMenu, which renders at every
    // width. The registry is primary IA, not account chrome.
    expect(allNavItems().map((item) => item.landing)).not.toContain('/alerts')
  })

  it('keeps `auth` in step with the router', () => {
    // Compared as two id-tagged lists rather than per-item assertions, so a mismatch names
    // the offending item in the diff (expect's message argument is linted away here).
    const declared = allNavItems().map((item) => `${item.id}: ${item.auth ?? false}`)
    const routed = allNavItems().map(
      (item) => `${item.id}: ${router.resolve(item.landing).meta.requiresAuth === true}`,
    )
    expect(declared).toEqual(routed)
  })

  it('gives every item a unique id', () => {
    const ids = allNavItems().map((item) => item.id)
    expect(new Set(ids).size).toBe(ids.length)
  })

  it('gives every group a unique id', () => {
    // The drawer flattens every menu's groups into zones and builds its game-heading ids
    // from the group id, so two groups sharing one would collide.
    const ids = NAV.flatMap((root) => (root.kind === 'menu' ? root.groups : [])).map(
      (group) => group.id,
    )
    expect(new Set(ids).size).toBe(ids.length)
  })
})

describe('resolveItem', () => {
  it('expands a per-game item over every game', () => {
    expect(warmTargets('cards')).toEqual(['/cards/mtg', '/cards/pkm'])
    // The one item whose landing and per-game rows sit under different prefixes: precons are
    // catalog data, but the browser itself lives inside the deck section.
    expect(warmTargets('precons')).toEqual(['/decks/mtg/precons', '/decks/pkm/precons'])
    expect(warmTargets('releases')).toEqual(['/releases/mtg', '/releases/pkm'])
    expect(warmTargets('trends')).toEqual(['/trends/mtg', '/trends/pkm'])
    expect(warmTargets('stats')).toEqual(['/stats/mtg', '/stats/pkm'])
  })

  it('names and draws a per-game row as its item — the game is the heading above it', () => {
    const resolved = resolveItem(itemById('cards'), GAMES)
    expect(resolved.perGame.map((entry) => [entry.game.id, entry.links])).toEqual([
      ['mtg', [{ label: 'Cards', to: '/cards/mtg', icon: Layers }]],
      ['pkm', [{ label: 'Cards', to: '/cards/pkm', icon: Layers }]],
    ])
  })

  it('drops games with no tools', () => {
    expect(warmTargets('tools')).toEqual([
      '/tools/mtg/life',
      '/tools/mtg/leagues',
      '/tools/mtg/play',
      '/tools/mtg',
    ])
  })

  it('names each tool row after its tool and trails the game with an "All tools" index', () => {
    const resolved = resolveItem(itemById('tools'), GAMES)
    expect(resolved.perGame).toHaveLength(1)
    expect(resolved.perGame[0]?.game.id).toBe('mtg')
    // The index row needn't repeat the game's name: the game is the heading over it. It
    // takes the Tools item's own glyph; each tool row takes its tool's.
    expect(resolved.perGame[0]?.links.map((link) => [link.label, link.kind, link.icon])).toEqual([
      ['Life counter', undefined, HeartPulse],
      ['Leagues', undefined, Trophy],
      ['Play online', undefined, Swords],
      ['All tools', 'index', Wrench],
    ])
  })

  it("carries a tool's maturity stage on its link so every nav shows the same chip", () => {
    const resolved = resolveItem(itemById('tools'), GAMES)
    expect(resolved.perGame[0]?.links.map((link) => [link.label, link.stage])).toEqual([
      ['Life counter', undefined],
      ['Leagues', undefined],
      ['Play online', 'alpha'],
      ['All tools', undefined],
    ])
  })

  it('leaves an item with no expansion as its landing alone', () => {
    expect(warmTargets('scan')).toEqual(['/scan'])
    expect(warmTargets('docs')).toEqual(['/docs'])
  })

  it('falls back to the landing when no game is known', () => {
    expect(itemWarmTargets(resolveItem(itemById('cards'), []))).toEqual(['/cards'])
  })
})

describe('resolveGroup', () => {
  const sectionRows = (groupId: string, games: readonly Game[]) =>
    resolveGroup(groupById(groupId), games).sections.map((section) => [
      section.game.id,
      section.links.map((link) => `${link.label} → ${link.to}`),
    ])

  it('names each game once, with every item narrowed to it beneath', () => {
    expect(sectionRows('library', GAMES)).toEqual([
      [
        'mtg',
        [
          'Collection → /collection/mtg',
          'Decks → /decks/mtg',
          'Binders → /binders/mtg',
          'Wish list → /wishlist/mtg',
        ],
      ],
      [
        'pkm',
        [
          'Collection → /collection/pkm',
          'Decks → /decks/pkm',
          'Binders → /binders/pkm',
          'Wish list → /wishlist/pkm',
        ],
      ],
    ])
  })

  it('links an expanded item only through its rows, and the rest once by landing', () => {
    // Scan has no per-game rows, so it is the one standalone item; the expanded items'
    // landings are not rendered again beside their rows.
    const resolved = resolveGroup(groupById('library'), GAMES)
    expect(resolved.standalone.map((item) => item.id)).toEqual(['scan'])
    expect(groupWarmTargets(resolved)).not.toContain('/collection')
  })

  it('drops a game that expands nothing in the group', () => {
    expect(sectionRows('tools', GAMES).map(([gameId]) => gameId)).toEqual(['mtg'])
    expect(resolveGroup(groupById('tools'), GAMES).standalone).toEqual([])
  })

  it('keeps every item reachable by its landing while no game is known', () => {
    // The games query unresolved or failed: no sections, and each item is a standalone row.
    const resolved = resolveGroup(groupById('catalog'), [])
    expect(resolved.sections).toEqual([])
    expect(resolved.standalone).toEqual(groupById('catalog').items)
    expect(groupWarmTargets(resolved)).toEqual(
      groupById('catalog').items.map((item) => item.landing),
    )
  })

  it('treats an item as standalone only when no game expanded it', () => {
    // Pokémon has no tools, so on its own the Tools item falls back to its landing…
    expect(resolveGroup(groupById('tools'), [GAMES[1]!]).standalone.map((i) => i.id)).toEqual([
      'tools',
    ])
    // …but beside a game with tools, its rows cover it.
    expect(resolveGroup(groupById('tools'), GAMES).standalone).toEqual([])
  })

  it('warms exactly the rendered links: section rows, then standalone landings', () => {
    const resolved = resolveGroup(groupById('library'), [GAMES[0]!])
    expect(groupWarmTargets(resolved)).toEqual([
      '/collection/mtg',
      '/decks/mtg',
      '/binders/mtg',
      '/wishlist/mtg',
      '/scan',
    ])
  })
})

describe('publicNavItems', () => {
  it('is account-free and excludes the bare API link', () => {
    const landings = publicNavItems().map((item) => item.landing)
    expect(publicNavItems().every((item) => !item.auth)).toBe(true)
    expect(landings).toContain('/scan')
    // /docs is a `kind: 'link'` root, so it stays in the footer's Project column.
    expect(landings).not.toContain('/docs')
    expect(landings).toContain('/decks')
  })
})

describe('the menu roots', () => {
  const menu = (id: string) => {
    const root = NAV.find((entry) => entry.kind === 'menu' && entry.id === id)
    if (!root || root.kind !== 'menu') throw new Error(`no \`${id}\` menu root`)
    return root
  }

  it('orders the roots Browse, Your library, Tools, then the bare API link', () => {
    expect(NAV.map((root) => (root.kind === 'menu' ? root.id : root.item.id))).toEqual([
      'browse',
      'library',
      'tools',
      'docs',
    ])
  })

  it('keeps Browse to the published catalog', () => {
    const browse = menu('browse')
    expect(browse.label).toBe('Browse')
    expect(browse.groups.map((group) => [group.id, group.label])).toEqual([['catalog', 'Catalog']])
    expect(browse.groups[0]?.items.map((item) => item.id)).toEqual([
      'cards',
      'sealed',
      'precons',
      'trends',
      'stats',
      'releases',
      'keywords',
      'rules',
    ])
  })

  it('gives the per-user surfaces their own Your library root', () => {
    const library = menu('library')
    expect(library.label).toBe('Your library')
    // The group keeps its own id and label: the drawer's zone heading reads it.
    expect(library.groups.map((group) => [group.id, group.label])).toEqual([
      ['library', 'Your library'],
    ])
    expect(library.groups[0]?.items.map((item) => item.id)).toEqual([
      'collection',
      'decks',
      'binders',
      'wishlist',
      'scan',
    ])
  })

  it('keeps the drawer zones and the footer in the same order as before the split', () => {
    const zones = NAV.flatMap((root) => (root.kind === 'menu' ? root.groups : []))
    expect(zones.map((group) => group.label)).toEqual(['Catalog', 'Your library', 'Tools'])
    expect(publicNavItems().map((item) => item.id)).toEqual([
      'cards',
      'sealed',
      'precons',
      'trends',
      'stats',
      'releases',
      'keywords',
      'rules',
      'collection',
      'decks',
      'binders',
      'wishlist',
      'scan',
      'tools',
    ])
  })
})

describe('activeNavLink', () => {
  const groups = NAV.flatMap((root) => (root.kind === 'menu' ? root.groups : [])).map((group) =>
    resolveGroup(group, GAMES),
  )
  const cases: Array<[path: string, link: string | null]> = [
    ['/cards/mtg', '/cards/mtg'],
    ['/cards/mtg/', '/cards/mtg'],
    ['/cards/mtg/cards/abc', '/cards/mtg'],
    ['/cards/pkm/sets/x', '/cards/pkm'],
    ['/collection/mtg/sets/x', '/collection/mtg'],
    // The deepest destination wins where one path sits inside another's.
    ['/decks/mtg/12', '/decks/mtg'],
    ['/decks/mtg/precons/a-slug', '/decks/mtg/precons'],
    ['/tools/mtg', '/tools/mtg'],
    ['/tools/mtg/life/9', '/tools/mtg/life'],
    ['/scan', '/scan'],
    // An all-games landing has no row of its own once a game expands the item.
    ['/cards', '/cards/mtg'],
    ['/tools', '/tools/mtg'],
    // Whole segments only, and pages outside the IA light nothing.
    ['/cards/mtgo', null],
    ['/', null],
    ['/profile', null],
    ['/u/alice-0001/mtg', null],
  ]
  it.each(cases)('%s belongs to %s', (path, link) => {
    expect(activeNavLink(path, groups)).toBe(link)
  })

  it('matches the landing rows while no game is known', () => {
    const bare = [resolveGroup(groupById('catalog'), [])]
    expect(activeNavLink('/cards/mtg/sets/x', bare)).toBe('/cards')
  })
})

describe('landingTabs', () => {
  const library = resolveGroup(groupById('library'), GAMES)
  const tos = (path: string) => landingTabs(path, library).map((tab) => tab.to)

  it("lists the page's own game's library on a per-game landing, without Scan", () => {
    expect(tos('/decks/pkm')).toEqual([
      '/collection/pkm',
      '/decks/pkm',
      '/binders/pkm',
      '/wishlist/pkm',
    ])
  })

  it('lists the all-games landings on one of those', () => {
    expect(tos('/wishlist')).toEqual(['/collection', '/decks', '/binders', '/wishlist'])
  })

  it('is empty on deeper pages and outside the library', () => {
    for (const path of ['/decks/mtg/12', '/collection/mtg/cards', '/scan', '/cards/mtg', '/']) {
      expect(tos(path)).toEqual([])
    }
  })
})
