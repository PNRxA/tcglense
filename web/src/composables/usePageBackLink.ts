import { computed, toValue, type ComputedRef, type MaybeRefOrGetter } from 'vue'
import { useRouter, type RouteLocationResolved } from 'vue-router'
import { usePageReferrer } from '@/router/pageReferrer'

/** A back link: where it goes and what it says. */
export interface BackLink {
  to: string
  label: string
}

// What to call the previous page, by its route name. A route not listed here still gets a link —
// "back" means the last page, whatever it was — labelled with the generic DEFAULT_LABEL.
const PAGE_LABELS: Record<string, string> = {
  home: 'Home',
  cards: 'All games',
  game: 'All sets',
  'game-cards': 'All cards',
  set: 'Set',
  card: 'Card',
  sealed: 'Sealed products',
  'game-sealed': 'Sealed products',
  'game-sealed-products': 'Sealed products',
  'game-sealed-set': 'Sealed products',
  'sealed-product': 'Sealed product',
  collection: 'Collection',
  'game-collection': 'Collection',
  'game-collection-cards': 'Collection',
  'game-collection-set': 'Collection',
  'game-collection-set-progress': 'Set progress',
  'game-collection-products': 'Collection',
  'game-collection-product-set': 'Collection',
  wishlists: 'Wish list',
  'game-wishlist': 'Wish list',
  'wishlist-cards': 'Wish list',
  'wishlist-set': 'Wish list',
  'wishlist-products': 'Wish list',
  'wishlist-product-set': 'Wish list',
  'game-decks': 'Decks',
  deck: 'Deck',
  'deck-needed': 'Cards needed',
  'deck-shared': 'Shared between decks',
  'public-deck': 'Deck',
  precons: 'Preconstructed decks',
  'precons-all': 'Preconstructed decks',
  'precon-set': 'Preconstructed decks',
  precon: 'Preconstructed deck',
  keyword: 'Keyword',
  'game-releases': 'Releases',
}

const DEFAULT_LABEL = 'Back'

export interface PageBackLinkOptions {
  /** Where the link goes when there is no previous in-app page (a direct load, a fresh tab). */
  fallback: MaybeRefOrGetter<BackLink>
  /** A view-specific label for some previous pages (e.g. the card's set name for a set-scoped
   * list); `undefined` defers to the shared route-name table. */
  label?: (from: RouteLocationResolved) => string | undefined
}

/**
 * The full-page detail views' "back" link (under the breadcrumbs): the last *page* the user was
 * on, as tracked by router/pageReferrer.ts — in-page navigations (opening/closing the detail
 * modal, a search/sort/page change) never move it, and it never carries modal state, so it can't
 * re-open a modal. Any previous page counts; the label comes from the view's own override, then
 * the route-name table, then a generic "Back". With no previous page it is the view's fallback.
 */
export function usePageBackLink(options: PageBackLinkOptions): ComputedRef<BackLink> {
  const router = useRouter()
  const referrer = usePageReferrer()

  return computed(() => {
    const path = referrer.value
    if (path === null) return toValue(options.fallback)
    const from = router.resolve(path)
    const name = typeof from.name === 'string' ? from.name : ''
    const label = options.label?.(from) ?? PAGE_LABELS[name] ?? DEFAULT_LABEL
    return { to: from.fullPath, label }
  })
}
