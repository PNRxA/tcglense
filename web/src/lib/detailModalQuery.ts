import type { LocationQuery, RouteParamsGeneric } from 'vue-router'
import { PRODUCT_CARDS_MODAL_SEARCH_KEYS, PRODUCT_OPENER_MODAL_KEYS } from '@/lib/productQueryKeys'
import { DETAIL_ORIGIN_KEY, type DetailOriginKind } from '@/lib/detailOrigin'

// The URL state the shared card/product detail modal owns, stripped in one place for anything
// that needs "this URL, minus the modal" — today the full-page back link's referrer
// (router/pageReferrer.ts). The modal (DetailDialogShell, mounted once in App.vue) is driven
// entirely off the current route's query, so "a page with a modal open" and "the same page with
// it closed" differ only in these keys:
//
// - the open item's id: `?card=<id>` / `?product=<id>` — DetailDialogShell's `queryKey` prop is
//   typed as the same DetailOriginKind union MODAL_ID_KEYS is keyed by, so adding or renaming a
//   kind is a type error until both agree;
// - the per-trip "opened from" marker `?openedFrom=` (DETAIL_ORIGIN_KEY, lib/detailOrigin.ts,
//   shared by import);
// - the product modal's per-item state — its namespaced card search and pack opener (issue
//   #448/#682; lib/productQueryKeys.ts). PRODUCT_MODAL_OWNED_KEYS below is the list
//   ProductDetailDialog hands the shell as `ownedKeys` and useDetailModalLink strips on a surface
//   swap, so those three share one definition;
// - `?game=` on a route without a `:game` path param (the public deck page), which
//   useDetailModalLink.open writes alongside the id.
//
// NOT enforced: DetailDialogShell does its own deletes on close/step/origin (`queryKey`,
// `ownedKeys`, DETAIL_ORIGIN_KEY, and on close an unconditional `delete next.game`) rather than
// calling stripDetailModalQuery. A new kind of modal-owned key must be added to both by hand.

/** The detail modal's own id keys, one per surface. A Record so a new DetailOriginKind fails to
 * type-check until it is listed here. */
const MODAL_ID_KEYS: Record<DetailOriginKind, true> = { card: true, product: true }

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
  for (const key of Object.keys(MODAL_ID_KEYS)) delete next[key]
  for (const key of PRODUCT_MODAL_OWNED_KEYS) delete next[key]
  delete next[DETAIL_ORIGIN_KEY]
  const game = params.game
  if (typeof game !== 'string' || !game) delete next.game
  return next
}
