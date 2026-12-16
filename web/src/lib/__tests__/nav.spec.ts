import { describe, expect, it } from 'vitest'
import type { Game } from '@/lib/api'
import {
  NAV,
  allNavItems,
  itemWarmTargets,
  publicNavItems,
  resolveItem,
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

describe('NAV destinations', () => {
  it('points every landing and per-game link at a real route', () => {
    for (const item of allNavItems()) {
      for (const to of itemWarmTargets(resolveItem(item, GAMES))) {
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
})

describe('resolveItem', () => {
  it('expands a per-game item over every game', () => {
    expect(warmTargets('cards')).toEqual(['/cards', '/cards/mtg', '/cards/pkm'])
    // The one item whose landing and per-game rows sit under different prefixes: precons are
    // catalog data, but the browser itself lives inside the deck section.
    expect(warmTargets('precons')).toEqual(['/precons', '/decks/mtg/precons', '/decks/pkm/precons'])
    // The release calendar is the plain shape — a hub plus a row per game under it.
    expect(warmTargets('releases')).toEqual(['/releases', '/releases/mtg', '/releases/pkm'])
    expect(warmTargets('trends')).toEqual(['/trends', '/trends/mtg', '/trends/pkm'])
    expect(warmTargets('stats')).toEqual(['/stats', '/stats/mtg', '/stats/pkm'])
  })

  it('drops games with no tools but still warms the hub', () => {
    expect(warmTargets('tools')).toEqual([
      '/tools',
      '/tools/mtg/life',
      '/tools/mtg/leagues',
      '/tools/mtg/play',
      '/tools/mtg',
    ])
  })

  it('trails each game with an index link to its own tools page', () => {
    const resolved = resolveItem(itemById('tools'), GAMES)
    expect(resolved.perGame).toHaveLength(1)
    expect(resolved.perGame[0]?.game.id).toBe('mtg')
    expect(resolved.perGame[0]?.links.map((link) => [link.label, link.kind])).toEqual([
      ['Life counter', undefined],
      ['Leagues', undefined],
      ['Play online', undefined],
      ['All Magic: The Gathering tools', 'index'],
    ])
  })

  it("carries a tool's maturity stage on its link so every nav shows the same chip", () => {
    const resolved = resolveItem(itemById('tools'), GAMES)
    expect(resolved.perGame[0]?.links.map((link) => [link.label, link.stage])).toEqual([
      ['Life counter', undefined],
      ['Leagues', undefined],
      ['Play online', 'alpha'],
      ['All Magic: The Gathering tools', undefined],
    ])
  })

  it('leaves an item with no expansion as its landing alone', () => {
    expect(warmTargets('scan')).toEqual(['/scan'])
    expect(warmTargets('docs')).toEqual(['/docs'])
  })
})

describe('publicNavItems', () => {
  it('is account-free and excludes the bare API link', () => {
    const landings = publicNavItems().map((item) => item.landing)
    expect(publicNavItems().every((item) => !item.auth)).toBe(true)
    expect(landings).not.toContain('/scan')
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
      'tools',
    ])
  })
})
