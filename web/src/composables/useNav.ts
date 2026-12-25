import { computed, type Component } from 'vue'
import { useRoute } from 'vue-router'
import { useGamesQuery } from '@/composables/useCatalog'
import {
  NAV,
  activeNavLink,
  landingLink,
  resolveGroup,
  type NavItem,
  type NavLink,
  type ResolvedGroup,
} from '@/lib/nav'

/**
 * The nav registry (`lib/nav.ts`) married to the games query — the reactive half of the seam,
 * kept out of the pure table so the footer can read the table without pulling in a query.
 *
 * Each menu group comes back regrouped by game (`resolveGroup`): one section per game, its
 * rows beneath it. Before the query resolves — or if it fails — `games` is `[]`, no item
 * expands, and every item falls back to a single row linking its all-games landing, so the
 * menus degrade to the plain list of destinations rather than to nothing.
 *
 * Nothing is memoised and no resolved state lives at module scope. Resolving ~10 items over a
 * couple of games is nanoseconds, and a cache here would only be a reactivity bug waiting for
 * a second TCG to arrive.
 */

/** The resolved analogue of `NavRoot`: a menu's groups come regrouped by game. */
export type ResolvedRoot =
  | { kind: 'menu'; id: string; label: string; icon: Component; groups: ResolvedGroup[] }
  | { kind: 'link'; item: NavItem }

/** `aria-current` for a nav link: this page, a page above it, or neither. */
export type AriaCurrent = 'page' | 'true' | undefined

export function useNav() {
  const { data } = useGamesQuery()
  const roots = computed<ResolvedRoot[]>(() => {
    const games = data.value?.data ?? []
    return NAV.map((root) =>
      root.kind === 'link'
        ? root
        : { ...root, groups: root.groups.map((group) => resolveGroup(group, games)) },
    )
  })

  // Which link the current page belongs to, for every surface at once: a row is `page` when it
  // links this very page and `true` when the page sits somewhere beneath it (a card under
  // Cards) — the two `aria-current` values, so it binds straight to the attribute.
  const route = useRoute()
  const active = computed(() =>
    activeNavLink(
      route.path,
      roots.value.flatMap((root) =>
        root.kind === 'link'
          ? [
              {
                group: { id: root.item.id, label: root.item.label, items: [root.item] },
                sections: [],
                standalone: [root.item],
              },
            ]
          : root.groups,
      ),
    ),
  )
  const currentFor = (to: string): AriaCurrent =>
    route.path === to ? 'page' : active.value === to ? 'true' : undefined

  /** The link a menu root is entered through: its first item's (Browse → Cards). */
  function entryLink(rootId: string): NavLink | undefined {
    const root = roots.value.find((entry) => entry.kind === 'menu' && entry.id === rootId)
    if (root?.kind !== 'menu') return undefined
    const group = root.groups[0]
    if (group?.sections[0]) return group.sections[0].links[0]
    return group?.standalone[0] && landingLink(group.standalone[0])
  }

  return { roots, active, currentFor, entryLink }
}
