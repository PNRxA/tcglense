import type { LocationQuery, RouteParamsGeneric } from 'vue-router'
import {
  PRODUCT_CARDS_MODAL_SEARCH_KEYS,
  PRODUCT_OPENER_MODAL_KEYS,
} from '@/composables/useProductCardsSearch'
import { DETAIL_ORIGIN_KEY, type DetailOriginKind } from '@/lib/detailOrigin'

// The single definition of the URL state the shared card/product detail modal owns. The modal
// (DetailDialogShell, mounted once in App.vue) is driven entirely off the current route's query,
// so "a page with a modal open" and "the same page with it closed" differ only in these keys:
//
// - the open item's id: `?card=<id>` / `?product=<id>` (each wrapper's `queryKey`);
// - the per-trip "opened from" marker `?openedFrom=` (lib/detailOrigin.ts);
// - the product modal's per-item state — its namespaced card search and pack opener (issue
//   #448/#682), which DetailDialogShell drops as `ownedKeys` and useDetailModalLink strips on a
//   surface swap;
// - `?game=` on a route without a `:game` path param (the public deck page), which
//   useDetailModalLink.open writes alongside the id and DetailDialogShell.close removes.
//
// Anything that needs "this URL, minus the modal" — the full-page back link's referrer
// (router/pageReferrer.ts) — strips through stripDetailModalQuery below rather than keeping a
// list of its own.

/** The detail modal's own id keys, one per surface (each wrapper's `queryKey`). */
export const DETAIL_MODAL_KINDS: readonly DetailOriginKind[] = ['card', 'product']

/** The query keys the sealed-product modal owns per open item (its namespaced card search and
 * pack opener). ProductDetailDialog hands these to the shell as `ownedKeys`; useDetailModalLink
 * strips them when a tile swaps surfaces. */
export const PRODUCT_MODAL_OWNED_KEYS: readonly string[] = [
  ...Object.values(PRODUCT_CARDS_MODAL_SEARCH_KEYS),
  ...Object.values(PRODUCT_OPENER_MODAL_KEYS),
]

/**
 * A copy of `query` with every key the detail modal owns removed — the same URL with no modal
 * open. List state (page, search, sort, ghosts, the full product page's own plain `q`/`sort`/
 * `pack`/`copies`…) is untouched. `params` are the route's params: `?game=` is only the modal's
 * on a route with no `:game` path param, so it is kept wherever the path carries the game.
 */
export function stripDetailModalQuery(
  query: LocationQuery,
  params: RouteParamsGeneric,
): LocationQuery {
  const next: LocationQuery = { ...query }
  for (const key of DETAIL_MODAL_KINDS) delete next[key]
  for (const key of PRODUCT_MODAL_OWNED_KEYS) delete next[key]
  delete next[DETAIL_ORIGIN_KEY]
  const game = params.game
  if (typeof game !== 'string' || !game) delete next.game
  return next
}
