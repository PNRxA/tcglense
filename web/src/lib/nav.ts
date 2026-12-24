import type { Component } from 'vue'
import {
  BookCopy,
  BookOpen,
  Boxes,
  CalendarDays,
  ChartColumn,
  Code,
  Compass,
  Heart,
  House,
  Layers,
  Library,
  LibraryBig,
  NotebookTabs,
  Package,
  Scale,
  ScanLine,
  TrendingUp,
  Wrench,
} from '@lucide/vue'
import type { Game } from '@/lib/api'
import { preconsPath } from '@/lib/precons'
import { releasesPath } from '@/lib/releases'
import { rulesPath } from '@/lib/rules'
import { STATS_HUB_PATH, statsPath } from '@/lib/statsPages'
import { toolPath, toolsFor, toolsPath, type ToolStage } from '@/lib/tools'
import { trendsPath } from '@/lib/trends'

/**
 * The navigation registry — the one place the app's information architecture is written down.
 *
 * A registry rather than hand-written menus, for the same reason `lib/tools.ts` is one: several
 * surfaces render this same tree — the sidebar / icon rail (`AppSidebar`), the phone's tab bar,
 * drawer and library tabs (`AppTabBar`, `MobileNav`, `LibraryTabs`) and the footer's Product
 * column (`AppFooter`) — and each used to spell it out by hand. That is exactly how Decks, Alerts and the Keyword glossary each reached one nav and
 * not the others: three copies mean three chances to forget one, and nothing fails when you
 * do. A destination added here appears on every surface at once, and prefetch warming is
 * *derived* — `groupWarmTargets` flattens the same resolved tree the templates render — so the
 * warm list cannot drift from the links either (a declared `prefetch` field would just be the
 * old bug re-admitted as schema).
 *
 * This module describes **structure and meaning only, never presentation**. No Tailwind
 * classes, no breakpoints, no icon sizes, no per-surface ordering or visibility flags: a
 * consumer decides how a role looks, the registry only says what the role IS — `kind: 'index'`
 * marks an "…and the rest" link, `auth` mirrors the router's `requiresAuth`. A field belongs
 * here only if two or more consumers read it *and* it is semantic.
 *
 * It is also deliberately pure — types, data, and plain functions of `Game`, with no Vue
 * reactivity and no composables. Per-game expansion is stored as a *function* of `Game` so the
 * table stays static while the expansion stays reactive: `composables/useNav.ts` marries it to
 * the games query, and `AppFooter` imports from here without breaking its "fully static: no
 * queries" promise.
 */

/** One rendered link. `kind` says what the link *is*, so a consumer can style the roles apart
 * without the registry knowing anything about styling. */
export interface NavLink {
  label: string
  to: string
  kind?: 'leaf' | 'index'
  /** The destination's own glyph. Which glyph names a destination is meaning, not styling;
   * how big it is and whether a surface shows it at all stays with the consumer. */
  icon?: Component
  /** The destination's maturity tag (a tool still in alpha), carried so every surface that
   * links it can show the same chip. Semantic — what the link leads to — not styling. */
  stage?: ToolStage
}

/**
 * One row an item expands into for one game, as `gameLinks` writes it. Only `to` is required:
 * a row sits under its game's heading, so by default it is named and drawn as the item itself
 * ("Cards" under "Magic: The Gathering") and `resolveItem` fills `label` and `icon` from the
 * item. An expansion that lists several distinct destinations (Tools) names each row.
 */
export type GameLink = Omit<NavLink, 'label'> & { label?: string }

/** One destination in the IA — a landing, plus the per-game rows it expands into. */
export interface NavItem {
  /** Stable seam consumers key presentation on (`SCAN_ID`). */
  id: string
  label: string
  icon: Component
  /** The all-games landing: the item's own destination. The menus link it only when no game
   * expands the item (see `resolveGroup`); the footer always does. */
  landing: string
  /** Per-game expansion. Omitted = the item is a single link everywhere. */
  gameLinks?: (game: Game) => GameLink[]
  /** Mirrors `requiresAuth` in the router. Metadata, not a visibility switch — both navs
   * deliberately show these signed out and let the route do the prompting. */
  auth?: boolean
}

/** A labelled column of items inside a menu root. */
export interface NavGroup {
  id: string
  label: string
  items: NavItem[]
}

/** A top-bar entry: either a menu that opens onto groups, or a bare link. */
export type NavRoot =
  | { kind: 'menu'; id: string; label: string; icon: Component; groups: NavGroup[] }
  | { kind: 'link'; item: NavItem }

/** The homepage. Not a `NAV` root — it is where the wordmark already goes, not part of the IA
 * tree the drawer and the footer list — but the sidebar and the tab bar both open with it. */
export const HOME_LINK: NavLink = { label: 'Home', to: '/', icon: House }

/** The one item consumers key presentation on: the tab bar's centre action, which the drawer
 * pins and the library tabs leave out. */
export const SCAN_ID = 'scan'

/** The common expansion: one row per game, under the item's own base path, named as the item. */
const perGame =
  (base: string) =>
  (game: Game): GameLink[] => [{ to: `${base}/${game.id}` }]

export const NAV: readonly NavRoot[] = [
  {
    kind: 'menu',
    id: 'browse',
    label: 'Browse',
    icon: Compass,
    groups: [
      {
        id: 'catalog',
        label: 'Catalog',
        items: [
          {
            id: 'cards',
            label: 'Cards',
            icon: Layers,
            landing: '/cards',
            gameLinks: perGame('/cards'),
          },
          {
            id: 'sealed',
            // "Sealed products", not the bare "Sealed" the two navs used as a compact label:
            // this is the name the app uses everywhere else — the `/sealed` view's own <h1>
            // and page title, the breadcrumbs, every section heading — and a registry label
            // that disagrees with the page it lands on is the drift this file exists to end.
            label: 'Sealed products',
            icon: Package,
            landing: '/sealed',
            gameLinks: perGame('/sealed'),
          },
          {
            id: 'precons',
            // Catalog, not "Your library": a precon is published game data anyone can read,
            // like a card or a sealed product — the library menu is the per-user surfaces.
            // Its per-game rows point into the deck section, where the browser lives, so the
            // path comes from `lib/precons` rather than the usual `perGame(base)` (the one
            // item whose landing and rows sit under different prefixes).
            label: 'Preconstructed decks',
            icon: Boxes,
            landing: '/precons',
            gameLinks: (game) => [{ to: preconsPath(game.id) }],
          },
          {
            id: 'trends',
            // Catalog: market-wide price movement is published price data, the same for every
            // visitor — the collection's own movers panel is the per-user twin.
            label: 'Market trends',
            icon: TrendingUp,
            landing: '/trends',
            gameLinks: (game) => [{ to: trendsPath(game.id) }],
          },
          {
            id: 'stats',
            // Catalog: aggregates over published card data, the same for every visitor.
            label: 'Statistics',
            icon: ChartColumn,
            landing: STATS_HUB_PATH,
            gameLinks: (game) => [{ to: statsPath(game.id) }],
          },
          {
            id: 'releases',
            // Catalog too: a release date is published game data, and the calendar is the
            // page behind the release heads-ups — the account-scoped opt-in stays in the
            // alert settings, reached from the page, not from here.
            label: 'Release calendar',
            icon: CalendarDays,
            landing: '/releases',
            gameLinks: (game) => [{ to: releasesPath(game.id) }],
          },
          {
            id: 'keywords',
            label: 'Keyword glossary',
            icon: BookOpen,
            landing: '/keywords',
            gameLinks: perGame('/keywords'),
          },
          {
            // Beside the glossary it explains: a keyword page links its rule, and the
            // rulebook is published game data like the rest of this group.
            id: 'rules',
            label: 'Comprehensive Rules',
            icon: Scale,
            landing: '/rules',
            gameLinks: (game) => [{ to: rulesPath(game.id) }],
          },
        ],
      },
    ],
  },
  {
    // Your own stuff gets its own root rather than sharing Browse: browsing published game
    // data and managing the per-user surfaces are different jobs. A signed-out visitor still
    // sees it — the route does the sign-in prompting (`auth` is metadata, not visibility).
    kind: 'menu',
    id: 'library',
    label: 'Your library',
    icon: LibraryBig,
    groups: [
      {
        id: 'library',
        label: 'Your library',
        items: [
          {
            id: 'collection',
            label: 'Collection',
            icon: Library,
            landing: '/collection',
            gameLinks: perGame('/collection'),
          },
          {
            id: 'decks',
            label: 'Decks',
            icon: BookCopy,
            landing: '/decks',
            gameLinks: perGame('/decks'),
          },
          {
            id: 'binders',
            label: 'Binders',
            icon: NotebookTabs,
            landing: '/binders',
            gameLinks: perGame('/binders'),
          },
          {
            id: 'wishlist',
            label: 'Wish list',
            icon: Heart,
            landing: '/wishlist',
            gameLinks: perGame('/wishlist'),
          },
          {
            id: SCAN_ID,
            label: 'Scan cards',
            icon: ScanLine,
            landing: '/scan',
            auth: true,
          },
        ],
      },
    ],
  },
  {
    // Tools keeps its own root too: a play aid is neither catalog data nor something you own.
    // One group, like Browse and Your library, so the menu shape stays uniform.
    kind: 'menu',
    id: 'tools',
    label: 'Tools',
    icon: Wrench,
    groups: [
      {
        id: 'tools',
        label: 'Tools',
        items: [
          {
            id: 'tools',
            label: 'Tools',
            icon: Wrench,
            landing: '/tools',
            // The one bespoke expansion, and the reason `gameLinks` is a function rather than
            // a base path: a game's tools come from the `lib/tools` registry, so each tool is
            // linked directly under its own name and glyph (with a small number of tools the
            // hop through the game index buys nothing) and the index trails as the "…and the
            // rest" row. That row needn't name the game: it sits under the game's heading. A
            // game with no tools returns nothing and `resolveItem` drops it — extending the
            // tools seam rather than forking a second copy of it here.
            gameLinks: (game) => {
              const tools = toolsFor(game.id)
              if (tools.length === 0) return []
              return [
                ...tools.map((tool) => ({
                  label: tool.name,
                  to: toolPath(game.id, tool.slug),
                  icon: tool.icon,
                  stage: tool.stage,
                })),
                { label: 'All tools', to: toolsPath(game.id), kind: 'index' },
              ]
            },
          },
        ],
      },
    ],
  },
  {
    // A bare link: the API reference has nothing to expand into.
    kind: 'link',
    item: { id: 'docs', label: 'API', icon: Code, landing: '/docs' },
  },
]

/** An item with its per-game expansion applied — games that expand to nothing are gone, and
 * every row carries its label and icon (the item's own unless the expansion named them). */
export interface ResolvedItem {
  item: NavItem
  perGame: Array<{ game: Game; links: NavLink[] }>
}

/** One game's rows within a group: every item's expansion for that game, in item order. */
export interface GameSection {
  game: Game
  links: NavLink[]
}

/**
 * A group as the menus render it: **by game**, not by item. Each game is named once, as the
 * heading over its rows, rather than repeated under every item it narrows. `standalone` holds
 * the items no game expanded — Scan, which has no per-game rows, and every item while the
 * games query is unresolved or failed — and each of those is linked once by its landing, so
 * no destination becomes unreachable in a degraded state. An item some game did expand is
 * *not* standalone: its rows already cover it, and its all-games landing stays one click away
 * on those pages (and in the footer).
 */
export interface ResolvedGroup {
  group: NavGroup
  /** In games-query order; a game that expands nothing in this group is absent. */
  sections: GameSection[]
  /** In registry order, after the sections. */
  standalone: NavItem[]
}

/**
 * Expand an item over the games registry.
 *
 * A game whose expansion is empty is dropped rather than rendered as an empty heading — that
 * is what makes a game with no tools vanish from the Tools menu while every other item still
 * lists it.
 */
export function resolveItem(item: NavItem, games: readonly Game[]): ResolvedItem {
  const expand = item.gameLinks
  if (!expand) return { item, perGame: [] }
  return {
    item,
    perGame: games
      .map((game) => ({
        game,
        links: expand(game).map((link) => ({
          ...link,
          label: link.label ?? item.label,
          icon: link.icon ?? item.icon,
        })),
      }))
      .filter((entry) => entry.links.length > 0),
  }
}

/** Regroup a group's items by game — the shape both navs render (see `ResolvedGroup`). */
export function resolveGroup(group: NavGroup, games: readonly Game[]): ResolvedGroup {
  const resolved = group.items.map((item) => resolveItem(item, games))
  const sections = games
    .map((game) => ({
      game,
      links: resolved.flatMap(
        (entry) => entry.perGame.find((expansion) => expansion.game.id === game.id)?.links ?? [],
      ),
    }))
    .filter((section) => section.links.length > 0)
  const standalone = resolved
    .filter((entry) => entry.perGame.length === 0)
    .map((entry) => entry.item)
  return { group, sections, standalone }
}

/** Every route chunk worth warming for an item, as a menu links it: its per-game rows, or its
 * landing when it has none. Derived from the resolved tree the templates render, so the two
 * can't disagree. */
export function itemWarmTargets(resolved: ResolvedItem): string[] {
  const rows = resolved.perGame.flatMap((entry) => entry.links.map((link) => link.to))
  return rows.length > 0 ? rows : [resolved.item.landing]
}

/** An item as the single link to its all-games landing. */
export function landingLink(item: NavItem): NavLink {
  return { label: item.label, to: item.landing, icon: item.icon }
}

/** Every link a group renders — its sections' rows, then its standalone landings. */
export function groupLinks(resolved: ResolvedGroup): NavLink[] {
  return [
    ...resolved.sections.flatMap((section) => section.links),
    ...resolved.standalone.map(landingLink),
  ]
}

/** Every path a group links — what a surface showing it warms. */
export function groupWarmTargets(resolved: ResolvedGroup): string[] {
  return groupLinks(resolved).map((link) => link.to)
}

/** Whether `path` is `base` or a page beneath it. Whole segments: `/decks` is not above
 * `/decksy`. */
const isUnder = (path: string, base: string) => path === base || path.startsWith(`${base}/`)

const trimSlash = (path: string) => (path.length > 1 ? path.replace(/\/+$/, '') : path)

/**
 * The link the current page belongs to, or `null` when no nav destination covers it (home, the
 * account pages, someone else's `/u/…` profile).
 *
 * The **longest** link at or above the path wins, so a card page lights Cards, a precon
 * (`/decks/{game}/precons/{slug}`) lights Preconstructed decks rather than Decks, and a life
 * game lights Life counter rather than the "All tools" index above it. An all-games landing
 * (`/cards`, which no row links once a game expands the item) belongs to its item's row for the
 * first game — its index row where the item has one.
 */
export function activeNavLink(path: string, groups: readonly ResolvedGroup[]): string | null {
  const here = trimSlash(path)
  let best: string | null = null
  for (const { to } of groups.flatMap(groupLinks)) {
    if (isUnder(here, to) && (best === null || to.length > best.length)) best = to
  }
  if (best !== null) return best
  for (const { group, sections } of groups) {
    const item = group.items.find((entry) => entry.landing === here)
    const rows = sections[0] && item?.gameLinks?.(sections[0].game)
    if (rows?.length) return (rows.find((row) => row.kind === 'index') ?? rows[0]!).to
  }
  return null
}

/**
 * The sibling tabs for a group's landing page: that game's rows on a per-game landing, the
 * all-games landings on one of those, and nothing on any deeper page. Scan is an action rather
 * than a sibling, so it is never a tab.
 */
export function landingTabs(path: string, { group, sections }: ResolvedGroup): NavLink[] {
  const here = trimSlash(path)
  const rows = sections.find((section) => section.links.some((link) => link.to === here))
  if (rows) return rows.links
  const landings = group.items.filter((item) => item.id !== SCAN_ID).map(landingLink)
  return landings.some((link) => link.to === here) ? landings : []
}

/** Every item across the tree, in registry order — the list the specs sweep. */
export function allNavItems(): NavItem[] {
  return NAV.flatMap((root) =>
    root.kind === 'link' ? [root.item] : root.groups.flatMap((group) => group.items),
  )
}

/**
 * The footer's Product column: the account-free items, **from menu roots only**.
 *
 * The `kind: 'link'` roots are excluded on purpose. `docs` is one, and in the footer the API
 * reference already lives in the Project column beside GitHub and Terms — moving it into
 * Product would be a regression dressed as consistency. Rather than special-casing `/docs`,
 * the rule is structural: the Product column lists what the primary menus browse into, and a
 * bare top-bar link is not that. `auth` items (Scan) are filtered out because the footer is
 * the one surface with no room to explain a sign-in prompt.
 */
export function publicNavItems(): NavItem[] {
  return NAV.flatMap((root) =>
    root.kind === 'menu' ? root.groups.flatMap((g) => g.items) : [],
  ).filter((item) => !item.auth)
}
