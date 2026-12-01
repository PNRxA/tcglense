// The URL query keys the sealed-product surfaces' per-product state rides: the "Cards in this
// product" search/sort (useProductCardsSearch) and the pack opener (PackOpener). Each comes as a
// pair of key sets — the plain names for the full product page, which owns its route, and
// namespaced ones for the detail modal, which overlays someone else's. Pure data, kept in `lib/`
// so the router's modal-stripping seam (lib/detailModalQuery.ts) can read the modal's keys
// without importing a composable.

/** The pair of URL query keys one "Cards in this product" list rides. Which pair a caller takes
 * depends on whether it owns the route it renders over — see the two constants below. */
export interface ProductCardsSearchKeys {
  /** Holds the committed Scryfall-style filter. */
  q: string
  /** Holds the `field:dir` sort. */
  sort: string
}

/** The keys for the full product page (`/sealed/:game/:id`, SealedProductView). It is the only
 * consumer of `?q=`/`?sort=` on its own route, so it takes the plain names — the ones existing
 * links and bookmarks already carry. */
export const PRODUCT_CARDS_SEARCH_KEYS: ProductCardsSearchKeys = { q: 'q', sort: 'sort' }

/** The keys for the detail modal (ProductDetailDialog). It overlays a *browse* route
 * (`/sealed/:game`) whose own list controls (`useCardSearch`) already own `?q=`/`?sort=`, and
 * neither surface can see the other — so sharing the plain names silently crosses them: the
 * modal would read the browse's product-name search as its Scryfall card filter (the two sort
 * option sets overlap, so a borrowed sort wouldn't even fail the clamp), and every modal
 * search/sort write would destroy the list state underneath. Namespacing keeps the modal's card
 * search deep-linkable and shareable while leaving the browse untouched. These keys belong to
 * the open *product*, not the overlay session: every transition that changes or removes
 * `?product=` strips them — a prev/next step and close (DetailDialogShell), the surface swaps
 * (CardTile/ProductTile) — and only a deep link arriving with `?product=` keeps them (#448). */
export const PRODUCT_CARDS_MODAL_SEARCH_KEYS: ProductCardsSearchKeys = { q: 'pq', sort: 'psort' }

/** The pair of URL query keys one pack opener rides (issue #682): the seed the run was rolled
 * with, and how many copies it opened. Same two-surface problem the card search above has —
 * the full page owns its route, the modal overlays someone else's — so it takes the same
 * shape, and both pairs are declared here so a surface adding modal-scoped state can't forget
 * to namespace it (or to list it in the modal's `ownedKeys`). */
export interface PackOpenerKeys {
  /** Holds the u32 seed, which IS the run — the same seed always deals the same cards. */
  pack: string
  /** Holds how many copies were opened (absent means one). */
  copies: string
}

/** The keys for the full product page (`/sealed/:game/:id`). It owns its own route, so the
 * plain names are the shareable contract: `/sealed/mtg/900002?pack=812345&copies=6`. */
export const PRODUCT_OPENER_KEYS: PackOpenerKeys = { pack: 'pack', copies: 'copies' }

/** The keys for the detail modal (ProductDetailDialog), namespaced for the same reason the
 * card search is: the modal overlays a *browse* route, and a seed left in that URL is not
 * inert like a stale search string — the next product opened would read it, auto-deal, and
 * fire an `/open` request for up to 36 packs nobody asked for. Like the card search, these
 * belong to the open *product*: every transition that changes or removes `?product=` strips
 * them (DetailDialogShell's `ownedKeys`, useDetailModalLink's tile swaps). */
export const PRODUCT_OPENER_MODAL_KEYS: PackOpenerKeys = { pack: 'ppack', copies: 'pcopies' }
