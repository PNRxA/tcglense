import { createRouter, createWebHistory, type RouteLocationNormalized } from 'vue-router'
import { loginRedirectQuery, safeInternalPath } from '@/lib/utils'
import { reloadOnChunkError } from './reloadOnChunkError'
import { trackPageReferrer } from './pageReferrer'
import { useAuthStore } from '@/stores/auth'
import { CONNECTED_APPS_ID } from '@/lib/oauthConsent'
// HomeView stays eager (it's the landing page — lazy-loading it just adds a chunk RTT to
// the most common first paint). The auth/profile/email views are lazy: they're reached
// rarely and don't belong in the initial bundle.
import HomeView from '@/views/HomeView.vue'

declare module 'vue-router' {
  interface RouteMeta {
    requiresAuth?: boolean
    requiresGuest?: boolean
    // An auth-flow page (sign-in, sign-up, password recovery, the emailed one-time-token links):
    // a detour, never a "previous page". router/pageReferrer.ts looks through it, so a back link
    // reached after signing in points where it would have without the detour.
    authFlow?: boolean
  }
}

const router = createRouter({
  history: createWebHistory(import.meta.env.BASE_URL),
  routes: [
    {
      // Public landing page — shown to everyone, signed in or not.
      path: '/',
      name: 'home',
      component: HomeView,
    },
    // Public card catalog. Browsing card data needs no account; collection
    // features (future) will. Views are lazy-loaded so they don't weigh down the
    // initial auth bundle. `props: true` passes route params straight in.
    {
      path: '/cards',
      name: 'cards',
      component: () => import('@/views/CardsView.vue'),
    },
    {
      path: '/cards/:game',
      name: 'game',
      component: () => import('@/views/GameView.vue'),
      props: true,
    },
    {
      path: '/cards/:game/cards',
      name: 'game-cards',
      component: () => import('@/views/CardsBrowseView.vue'),
      props: true,
    },
    {
      path: '/cards/:game/cards/:id',
      name: 'card',
      component: () => import('@/views/CardDetailView.vue'),
      props: true,
    },
    {
      path: '/cards/:game/sets/:code',
      name: 'set',
      component: () => import('@/views/SetView.vue'),
      props: true,
    },
    // Sealed products (booster boxes, bundles, decks): a top-level section of its own
    // (sibling to /cards, /collection, /wishlist) — an all-games landing, a per-game set-tile
    // landing, a flat browse/filter grid (every product, or scoped to one set), and a
    // per-product detail page with a price-history chart, mirroring the card views. Public,
    // like the catalog.
    {
      path: '/sealed',
      name: 'sealed',
      component: () => import('@/views/SealedGamesView.vue'),
    },
    {
      path: '/sealed/:game',
      name: 'game-sealed',
      component: () => import('@/views/SealedGameView.vue'),
      props: true,
    },
    // The flat filterable grid of a game's sealed products, or scoped to one set — the
    // click-through target of the landing's set tiles, mirroring the catalog's
    // /cards/:game/cards and /cards/:game/sets/:code split. Both static-lead paths outrank the
    // `/sealed/:game/:id` product-detail route below in vue-router's specificity ranking (a
    // static segment scores above a param at the same depth, regardless of declaration order),
    // so a `products` or `sets` slug is never captured as a product id.
    {
      path: '/sealed/:game/products',
      name: 'game-sealed-products',
      component: () => import('@/views/SealedBrowseView.vue'),
      props: true,
    },
    {
      path: '/sealed/:game/sets/:code',
      name: 'game-sealed-set',
      component: () => import('@/views/SealedBrowseView.vue'),
      props: true,
    },
    {
      path: '/sealed/:game/:id',
      name: 'sealed-product',
      component: () => import('@/views/SealedProductView.vue'),
      props: true,
    },
    // Per-user collections. Public routes (no requiresAuth) so a signed-out visitor
    // can reach them; the game view prompts them to sign in / sign up rather than
    // bouncing to /login. Lazy-loaded like the catalog views.
    {
      path: '/collection',
      name: 'collection',
      component: () => import('@/views/CollectionsView.vue'),
    },
    {
      path: '/collection/:game',
      name: 'game-collection',
      component: () => import('@/views/GameCollectionView.vue'),
      props: true,
    },
    // How complete every held set is: the landing's "Set progress" strip in full.
    {
      path: '/collection/:game/set-progress',
      name: 'game-collection-set-progress',
      component: () => import('@/views/CollectionSetProgressView.vue'),
      props: true,
    },
    // Every owned card in a game, or scoped to one set — the collection's browse grids,
    // mirroring the catalog's /cards/:game/cards and /cards/:game/sets/:code split.
    {
      path: '/collection/:game/cards',
      name: 'game-collection-cards',
      component: () => import('@/views/CollectionBrowseView.vue'),
      props: true,
    },
    {
      path: '/collection/:game/sets/:code',
      name: 'game-collection-set',
      component: () => import('@/views/CollectionBrowseView.vue'),
      props: true,
    },
    // The owned sealed products in a game, or scoped to one set — the sealed mirror of the
    // collection's card browse grids, clicked into from the landing's set tiles. Same public
    // route pattern (no requiresAuth; the view prompts a signed-out visitor to sign in).
    {
      path: '/collection/:game/products',
      name: 'game-collection-products',
      component: () => import('@/views/ProductHoldingsBrowseView.vue'),
      props: (route) => ({ game: route.params.game, list: 'collection' }),
    },
    {
      path: '/collection/:game/products/sets/:code',
      name: 'game-collection-product-set',
      component: () => import('@/views/ProductHoldingsBrowseView.vue'),
      props: (route) => ({ game: route.params.game, code: route.params.code, list: 'collection' }),
    },
    // Camera/webcam card scanner — OCRs a physical card and rapid-adds it to the
    // collection. Auth-gated (it writes holdings) and lazy-loaded: the on-device OCR
    // engine (tesseract.js) is a heavy payload that must not weigh down the app bundle,
    // so it only loads when this view — and then only when a scan starts — is reached.
    {
      path: '/scan',
      name: 'scan',
      component: () => import('@/views/ScanView.vue'),
    },
    // Per-user wish lists (issue #167) — the collection's twin for cards the user wants
    // to buy. Same public-route pattern: signed-out visitors get an in-view sign-in
    // prompt rather than a bounce to /login.
    {
      path: '/wishlist',
      name: 'wishlists',
      component: () => import('@/views/WishlistsView.vue'),
    },
    {
      path: '/wishlist/:game',
      name: 'game-wishlist',
      component: () => import('@/views/GameWishlistView.vue'),
      props: true,
    },
    // Every wishlisted card in a game, or scoped to one set — the wish list's browse
    // grids, mirroring the collection's /collection/:game/cards and .../sets/:code split.
    {
      path: '/wishlist/:game/cards',
      name: 'wishlist-cards',
      component: () => import('@/views/WishlistBrowseView.vue'),
      props: true,
    },
    {
      path: '/wishlist/:game/sets/:code',
      name: 'wishlist-set',
      component: () => import('@/views/WishlistBrowseView.vue'),
      props: true,
    },
    // The wanted sealed products in a game, or scoped to one set — the wish-list twin of the
    // collection product browse grids, clicked into from the landing's set tiles. Same public
    // route pattern (no requiresAuth; the view prompts a signed-out visitor to sign in).
    {
      path: '/wishlist/:game/products',
      name: 'wishlist-products',
      component: () => import('@/views/ProductHoldingsBrowseView.vue'),
      props: (route) => ({ game: route.params.game, list: 'wishlist' }),
    },
    {
      path: '/wishlist/:game/products/sets/:code',
      name: 'wishlist-product-set',
      component: () => import('@/views/ProductHoldingsBrowseView.vue'),
      props: (route) => ({ game: route.params.game, code: route.params.code, list: 'wishlist' }),
    },
    // Per-user decks (issue #363): build and organise decks of cards into user-orderable
    // sections (Archidekt-style categories) and folders, with per-deck public sharing. Same
    // public-route pattern as the collection — a signed-out visitor gets an in-view sign-in
    // prompt rather than a bounce to /login.
    {
      path: '/decks',
      name: 'decks',
      component: () => import('@/views/DecksView.vue'),
    },
    {
      path: '/decks/:game',
      name: 'game-decks',
      component: () => import('@/views/GameDecksView.vue'),
      props: true,
    },
    // Static `needed` outranks the dynamic `:id` below in vue-router, so a deck id can't
    // shadow the cards-needed list (issue #499). Declared first for clarity too.
    {
      path: '/decks/:game/needed',
      name: 'deck-needed',
      component: () => import('@/views/DeckNeededView.vue'),
      props: true,
    },
    // Its other half (issue #762): the cards you own that your decks run in more copies than
    // you hold. Static, so it too outranks `:id`; signed-out visitors get the in-view prompt.
    {
      path: '/decks/:game/shared',
      name: 'deck-shared',
      component: () => import('@/views/DeckSharedView.vue'),
      props: true,
    },
    // Preconstructed decks: the published decklists that shipped with a set, browsable
    // beside your own. Public catalog data (no `requiresAuth`) and indexable — signing in
    // only adds "Copy to my decks". Static `precons` outranks the dynamic `:id` below in
    // vue-router, the same precedence `needed` above relies on.
    // The all-games precon hub. It sits at the top level (beside `/cards`, `/sealed`,
    // `/keywords`) because that's what it is — a catalog landing, and the shape the nav
    // registry expands every catalog item into; its per-game rows land in the deck section,
    // where the surface itself lives.
    {
      path: '/precons',
      name: 'precon-games',
      component: () => import('@/views/PreconGamesView.vue'),
    },
    {
      path: '/decks/:game/precons',
      name: 'precons',
      component: () => import('@/views/PreconsView.vue'),
      props: true,
    },
    // Static `all` / `sets` are declared BEFORE the `:slug` detail below, so a precon slug can
    // never shadow them — the same ordering `/decks/:game/needed` relies on above. One
    // component serves both browse routes (the set-scoped one just pins its filter), exactly
    // as SealedBrowseView serves the sealed pair.
    {
      path: '/decks/:game/precons/all',
      name: 'precons-all',
      component: () => import('@/views/PreconsBrowseView.vue'),
      props: true,
    },
    {
      path: '/decks/:game/precons/sets/:code',
      name: 'precon-set',
      component: () => import('@/views/PreconsBrowseView.vue'),
      props: true,
    },
    {
      path: '/decks/:game/precons/:slug',
      name: 'precon',
      component: () => import('@/views/PreconDeckView.vue'),
      props: true,
    },
    {
      path: '/decks/:game/:id',
      name: 'deck',
      component: () => import('@/views/DeckView.vue'),
      props: true,
    },
    // Per-user binders: pages of card pockets, linked to the collection or standalone, with
    // per-binder public sharing. The decks' route pattern — the hub and a game's shelf prompt a
    // signed-out visitor in place; a single binder needs a session.
    {
      path: '/binders',
      name: 'binders',
      component: () => import('@/views/BindersView.vue'),
    },
    {
      path: '/binders/:game',
      name: 'game-binders',
      component: () => import('@/views/GameBindersView.vue'),
      props: true,
    },
    {
      path: '/binders/:game/:id',
      name: 'binder',
      component: () => import('@/views/BinderView.vue'),
      props: true,
      meta: { requiresAuth: true },
    },
    // Public, shareable collections (issues #361/#362): a user's profile and the read-only
    // view of a game collection they've made public, addressed by their handle
    // (`{username}-{discriminator}`). No requiresAuth — anyone can view — and indexable, so
    // shared links preview and rank. Lazy-loaded like the rest.
    {
      path: '/u/:handle',
      name: 'public-profile',
      component: () => import('@/views/PublicProfileView.vue'),
      props: true,
    },
    {
      path: '/u/:handle/:game',
      name: 'public-collection',
      component: () => import('@/views/PublicCollectionView.vue'),
      props: true,
    },
    // The read-only card grids for a public collection — every card, or scoped to one set
    // (mirrors the authed collection's /cards and /sets/:code split).
    {
      path: '/u/:handle/:game/cards',
      name: 'public-collection-cards',
      component: () => import('@/views/PublicCollectionBrowseView.vue'),
      props: true,
    },
    {
      path: '/u/:handle/:game/sets/:code',
      name: 'public-collection-set',
      component: () => import('@/views/PublicCollectionBrowseView.vue'),
      props: true,
    },
    // The read-only sealed-product grids for a public collection — every owned product, or
    // scoped to one set — clicked into from the public landing's sealed set tiles (the public
    // mirror of the authed /collection/:game/products split). `products` is a static 3rd
    // segment, distinct from the `cards`/`sets` siblings above.
    {
      path: '/u/:handle/:game/products',
      name: 'public-collection-products',
      component: () => import('@/views/PublicProductBrowseView.vue'),
      props: true,
    },
    {
      path: '/u/:handle/:game/products/sets/:code',
      name: 'public-collection-product-set',
      component: () => import('@/views/PublicProductBrowseView.vue'),
      props: true,
    },
    // Public, shareable wish lists (issue #493): the read-only mirror of the public collection
    // views above, under a static `wishlist` segment that outranks `/u/:handle/:game` in
    // vue-router (like the `decks` segment). Landing + card grids + sealed-product grids, all
    // read-only and indexable. `PublicProductBrowseView` is reused with `list: 'wishlist'`.
    {
      path: '/u/:handle/wishlist/:game',
      name: 'public-wishlist',
      component: () => import('@/views/PublicWishlistView.vue'),
      props: true,
    },
    {
      path: '/u/:handle/wishlist/:game/cards',
      name: 'public-wishlist-cards',
      component: () => import('@/views/PublicWishlistBrowseView.vue'),
      props: true,
    },
    {
      path: '/u/:handle/wishlist/:game/sets/:code',
      name: 'public-wishlist-set',
      component: () => import('@/views/PublicWishlistBrowseView.vue'),
      props: true,
    },
    {
      path: '/u/:handle/wishlist/:game/products',
      name: 'public-wishlist-products',
      component: () => import('@/views/PublicProductBrowseView.vue'),
      props: (route) => ({
        handle: route.params.handle,
        game: route.params.game,
        list: 'wishlist',
      }),
    },
    {
      path: '/u/:handle/wishlist/:game/products/sets/:code',
      name: 'public-wishlist-product-set',
      component: () => import('@/views/PublicProductBrowseView.vue'),
      props: (route) => ({
        handle: route.params.handle,
        game: route.params.game,
        code: route.params.code,
        list: 'wishlist',
      }),
    },
    // A shared public deck (issue #363), addressed by handle + deck id. The static `decks`
    // segment outranks the `/u/:handle/:game` public-collection routes, so no game slug can
    // ever be mistaken for it. Public + indexable, like the shared collections.
    {
      path: '/u/:handle/decks/:id',
      name: 'public-deck',
      component: () => import('@/views/PublicDeckView.vue'),
      props: true,
    },
    // A shared public binder — the static `binders` segment outranks `/u/:handle/:game` the
    // same way `decks` does.
    {
      path: '/u/:handle/binders/:id',
      name: 'public-binder',
      component: () => import('@/views/PublicBinderView.vue'),
      props: true,
    },
    // Interactive public-API reference (issue #284). Public and indexable; linked from
    // the sidebar and the footer. Lazy-loaded — the Scalar bundle is heavy and must
    // stay out of the app's initial payload.
    { path: '/docs', name: 'docs', component: () => import('@/views/DocsView.vue') },
    // The rules-keyword glossary: a game hub, each game's A–Z index, and a page per
    // keyword — the last is what a search like "tcglense vigilance" is meant to land on.
    // Public and indexable, and advertised in the sitemap (`pages_body` in
    // api/src/handlers/sitemap.rs, which builds the same paths).
    //
    // Game-scoped like the rest of the catalog (`/cards/:game/…`, `/sealed/:game/…`), so
    // a second TCG's glossary needs no new route shape and moves no existing URL.
    {
      path: '/keywords',
      name: 'keywords',
      component: () => import('@/views/KeywordGamesView.vue'),
    },
    {
      path: '/keywords/:game',
      name: 'game-keywords',
      component: () => import('@/views/KeywordsView.vue'),
      props: true,
    },
    {
      path: '/keywords/:game/:slug',
      name: 'keyword',
      component: () => import('@/views/KeywordView.vue'),
      props: true,
    },
    // The Comprehensive Rules (issue #761): a game hub, each game's contents + search, and a
    // page per entry — any section, rule or subrule by its number (`/rules/mtg/702.19b`), the
    // deep link a "see rule 702.19" cross-reference or a keyword page's rule link lands on.
    // Public and indexable; the sitemap (`pages_body` in api/src/handlers/sitemap.rs) lists
    // the hub, each game and its nine sections only — never a URL per rule.
    //
    // Game-scoped like the keyword glossary above, so a second game's rulebook needs no new
    // route shape and moves no existing URL.
    {
      path: '/rules',
      name: 'rules',
      component: () => import('@/views/RulesGamesView.vue'),
    },
    {
      path: '/rules/:game',
      name: 'game-rules',
      component: () => import('@/views/RulesView.vue'),
      props: true,
    },
    {
      path: '/rules/:game/:number',
      name: 'rule',
      component: () => import('@/views/RuleView.vue'),
      props: true,
    },
    // The release calendar (issue #679): the all-games hub and each game's month view. Public
    // catalog data (no `requiresAuth`) and indexable — the page behind the release heads-ups,
    // whose "get a heads-up" button is the only thing that leads to a signed-in surface.
    {
      path: '/releases',
      name: 'release-games',
      component: () => import('@/views/ReleaseGamesView.vue'),
    },
    {
      path: '/releases/:game',
      name: 'game-releases',
      component: () => import('@/views/ReleaseCalendarView.vue'),
      props: true,
    },
    // Market trends: the all-games hub and each game's catalog-wide price movement (gainers,
    // losers, breadth, rarity / price-tier / set breakdowns). Public catalog data (no
    // `requiresAuth`) and indexable — advertised in the sitemap (`pages_body` in
    // api/src/handlers/sitemap.rs). The view state (window, singles/sealed, ranking, floor)
    // rides the query string, so the canonical URL is the bare path.
    {
      path: '/trends',
      name: 'trend-games',
      component: () => import('@/views/TrendGamesView.vue'),
    },
    {
      path: '/trends/:game',
      name: 'game-trends',
      component: () => import('@/views/TrendsView.vue'),
      props: true,
    },
    // Statistics: the all-games hub, each game's landing (a tile per page in
    // `lib/statsPages.ts`) and the stats pages under it. Public catalog data (no
    // `requiresAuth`), the same for every visitor. A new stats page adds its route here,
    // beside its siblings, and its entry to `STATS_PAGES`.
    {
      path: '/stats',
      name: 'stats-games',
      component: () => import('@/views/StatsGamesView.vue'),
    },
    {
      path: '/stats/:game',
      name: 'game-stats',
      component: () => import('@/views/StatsView.vue'),
      props: true,
    },
    {
      path: '/stats/:game/timeline',
      name: 'stats-timeline',
      component: () => import('@/views/StatsTimelineView.vue'),
      props: true,
    },
    {
      path: '/stats/:game/records',
      name: 'stats-records',
      component: () => import('@/views/StatsRecordsView.vue'),
      props: true,
    },
    {
      path: '/stats/:game/color-pie',
      name: 'stats-color-pie',
      component: () => import('@/views/StatsColorPieView.vue'),
      props: true,
    },
    {
      path: '/stats/:game/function-tags',
      name: 'stats-function-tags',
      component: () => import('@/views/StatsFunctionTagsView.vue'),
      props: true,
    },
    // The tag browser: one view, two literal routes (one per Tagger vocabulary) rather than a
    // `:kind(function|art)` param, so the API's route mirror (`spa/routes.rs`) can list both and
    // any other kind is a plain 404.
    {
      path: '/stats/:game/tags/function',
      name: 'stats-tags-function',
      component: () => import('@/views/StatsTagsView.vue'),
      props: (route) => ({ game: route.params.game, kind: 'function' }),
    },
    {
      path: '/stats/:game/tags/art',
      name: 'stats-tags-art',
      component: () => import('@/views/StatsTagsView.vue'),
      props: (route) => ({ game: route.params.game, kind: 'art' }),
    },
    // Statistics: each game's reprint watch (most reprinted, due for a reprint, the Reserved
    // List, price gaps). Public catalog data, no parameters.
    {
      path: '/stats/:game/reprints',
      name: 'stats-reprints',
      component: () => import('@/views/ReprintStatsView.vue'),
      props: true,
    },
    {
      path: '/stats/:game/artists',
      name: 'stats-artists',
      component: () => import('@/views/ArtistStatsView.vue'),
      props: true,
    },
    // The stats hub's `precons` page: catalog-wide precon stats (`GET
    // /api/games/{game}/stats/precons`). Unlike its shell-only siblings, the API serves its head
    // (`Page::PreconStats`) from `preconStatsPageMeta`.
    {
      path: '/stats/:game/precons',
      name: 'stats-precons',
      component: () => import('@/views/PreconStatsView.vue'),
      props: true,
    },
    // The commander landscape (a `STATS_PAGES` entry like its siblings above): commanders per
    // colour identity and by year, combos, Game Changers and popular commanders. Public,
    // indexable, no view state in the URL; its head is also served by the API (`spa/`).
    {
      path: '/stats/:game/commander',
      name: 'commander-stats',
      component: () => import('@/views/CommanderStatsView.vue'),
      props: true,
    },
    // Tools: the play aids that sit beside the catalog rather than inside it. Same shape as
    // the keyword glossary — a game hub, each game's index, then the tool — so a second tool
    // (or a second game's tools) needs no new route shape. The two hub pages are public and
    // indexable; the counter itself is per-user, so its views prompt for sign-in in place
    // rather than bouncing to /login (the collection idiom) and are `noindex`.
    { path: '/tools', name: 'tools', component: () => import('@/views/ToolsView.vue') },
    {
      path: '/tools/:game',
      name: 'game-tools',
      component: () => import('@/views/GameToolsView.vue'),
      props: true,
    },
    {
      path: '/tools/:game/life',
      name: 'life-counter',
      component: () => import('@/views/LifeCounterView.vue'),
      props: true,
    },
    // Static `decks` must be declared BEFORE the `:sessionId` sibling below, or a link to the
    // deck records would resolve as a game whose id is "decks" (the same ordering the deck
    // surface's own `/decks/:game/needed` relies on).
    {
      path: '/tools/:game/life/decks',
      name: 'life-deck-records',
      component: () => import('@/views/LifeDeckStatsView.vue'),
      props: true,
    },
    {
      path: '/tools/:game/life/stats',
      name: 'life-play-stats',
      component: () => import('@/views/LifePlayStatsView.vue'),
      props: true,
    },
    {
      path: '/tools/:game/life/:sessionId',
      name: 'life-session',
      component: () => import('@/views/LifeSessionView.vue'),
      props: true,
    },
    // Leagues: pairings + standings over life-counter games. Same two-level shape as the life
    // counter (a list, then one league), but the pages are wholly per-user — there is nothing to
    // show a signed-out visitor — so they take the router's sign-in guard instead of an in-place
    // prompt.
    {
      path: '/tools/:game/leagues',
      name: 'leagues',
      component: () => import('@/views/LeaguesView.vue'),
      props: true,
      meta: { requiresAuth: true },
    },
    {
      path: '/tools/:game/leagues/:leagueId',
      name: 'league',
      component: () => import('@/views/LeagueView.vue'),
      props: true,
      meta: { requiresAuth: true },
    },
    // The play table (issue: online manual games). Same two-level shape as the life counter —
    // a hub, then one room — but neither page requires an account: a room is reached by its
    // invite code and a guest holds their seat with a per-seat token (`lib/playSeat.ts`), so
    // the hub prompts for sign-in *in place* for the parts that need one (creating a room,
    // listing yours) while join-by-code keeps working signed out. The static hub is declared
    // before its `:code` sibling for the same reason `life/decks` leads `life/:sessionId`.
    {
      path: '/tools/:game/play',
      name: 'play-hub',
      component: () => import('@/views/PlayHubView.vue'),
      props: true,
    },
    {
      path: '/tools/:game/play/:code',
      name: 'play-room',
      component: () => import('@/views/PlayRoomView.vue'),
      props: true,
    },
    // Legal pages, linked from the site footer. Public and indexable.
    { path: '/terms', name: 'terms', component: () => import('@/views/TermsView.vue') },
    { path: '/privacy', name: 'privacy', component: () => import('@/views/PrivacyPolicyView.vue') },
    {
      path: '/profile',
      name: 'profile',
      component: () => import('@/views/ProfileView.vue'),
      meta: { requiresAuth: true },
      // An old `/profile#connected-apps` link is sent on to /integrations by
      // `redirectLegacyConnectedApps` (a global guard, below).
    },
    // API keys + OAuth-connected apps (and the MCP server URL), split off the profile page.
    // The homepage AI-assistant row deep-links its Connected apps card (`CONNECTED_APPS_PATH`).
    // Shown as "API & apps" but routed at /integrations: an SPA path must never start with
    // `/api`. The Vite dev/preview proxy (which the e2e run also uses) matches `/api` as a
    // plain string prefix, so a hard load of e.g. `/api-keys` would go to the backend and
    // 404. The deploy proxies match `/api/` by path segment; the stricter rule keeps dev and
    // production in step.
    {
      path: '/integrations',
      name: 'integrations',
      component: () => import('@/views/IntegrationsView.vue'),
      meta: { requiresAuth: true },
    },
    // Personal display preferences (card size, bulk threshold). Signed-in only, like the
    // profile page — the bulk threshold shapes the collection value the account owns.
    {
      path: '/settings',
      name: 'settings',
      component: () => import('@/views/SettingsView.vue'),
      meta: { requiresAuth: true },
    },
    // Price alerts (issue #525): manage below/above threshold alerts on cards + sealed
    // products and the notification channels they deliver to. Signed-in only.
    {
      path: '/alerts',
      name: 'alerts',
      component: () => import('@/views/AlertsView.vue'),
      meta: { requiresAuth: true },
    },
    // Thermal printers: list/rename/unpair/test print, and approving a printer's pairing code.
    // A printer's QR opens /printers/pair?code=…; requiresAuth carries the full path + query
    // through sign-in (`loginRedirectQuery(to.fullPath)`). Both pages show a "not enabled"
    // state when the server runs without PRINTERS_ENABLED.
    {
      path: '/printers',
      name: 'printers',
      component: () => import('@/views/PrintersView.vue'),
      meta: { requiresAuth: true },
    },
    {
      path: '/printers/pair',
      name: 'printer-pair',
      component: () => import('@/views/PrinterPairView.vue'),
      meta: { requiresAuth: true },
    },
    // Life-counter devices (LIFE_DEVICES_ENABLED): list/rename/unpair, and approving a device's
    // pairing code — the printers' twin. A device's QR opens /life-devices/pair?code=…; both
    // pages show a "not enabled" state when the server runs without the flag.
    {
      path: '/life-devices',
      name: 'life-devices',
      component: () => import('@/views/LifeDevicesView.vue'),
      meta: { requiresAuth: true },
    },
    {
      path: '/life-devices/pair',
      name: 'life-device-pair',
      component: () => import('@/views/LifeDevicePairView.vue'),
      meta: { requiresAuth: true },
    },
    // E-paper card displays (CARD_DISPLAYS_ENABLED): list/rename/unpair/clear, and approving a
    // display's pairing code (its QR opens /card-displays/pair?code=…). Same rules as above.
    {
      path: '/card-displays',
      name: 'card-displays',
      component: () => import('@/views/CardDisplaysView.vue'),
      meta: { requiresAuth: true },
    },
    {
      path: '/card-displays/pair',
      name: 'card-display-pair',
      component: () => import('@/views/CardDisplayPairView.vue'),
      meta: { requiresAuth: true },
    },
    {
      path: '/login',
      name: 'login',
      component: () => import('@/views/LoginView.vue'),
      meta: { requiresGuest: true, authFlow: true },
    },
    // CLI browser (loopback) sign-in consent page (RFC 8252 + PKCE). `tcglense
    // login` opens this with the loopback redirect + PKCE challenge in the query;
    // the user approves here and the browser relays a one-time code back to the
    // CLI. requiresAuth so a signed-out user is bounced to /login and returned.
    {
      path: '/cli-login',
      name: 'cli-login',
      component: () => import('@/views/CliLoginView.vue'),
      meta: { requiresAuth: true },
    },
    // OAuth consent for MCP assistants (Claude, ChatGPT, …) and REST API apps: the authorization
    // server's `authorization_endpoint`. requiresAuth bounces a signed-out user through
    // login and back with the full authorization query (see `loginRedirectQuery`).
    {
      path: '/oauth/authorize',
      name: 'oauth-authorize',
      component: () => import('@/views/OAuthAuthorizeView.vue'),
      meta: { requiresAuth: true },
    },
    {
      path: '/register',
      name: 'register',
      component: () => import('@/views/RegisterView.vue'),
      meta: { requiresGuest: true, authFlow: true },
    },
    // Emailed-link + recovery routes. Deliberately public (no requiresGuest): a
    // signed-in user clicking an emailed complete-registration / verify / reset
    // link must reach the view — the guest guard would bounce them to '/' before
    // the token is consumed.
    {
      // Step two of the email-first registration: the emailed link lands here with
      // ?token=… to choose a password and sign in.
      path: '/complete-registration',
      name: 'complete-registration',
      component: () => import('@/views/CompleteRegistrationView.vue'),
      meta: { authFlow: true },
    },
    {
      path: '/forgot-password',
      name: 'forgot-password',
      component: () => import('@/views/ForgotPasswordView.vue'),
      meta: { authFlow: true },
    },
    {
      path: '/reset-password',
      name: 'reset-password',
      component: () => import('@/views/ResetPasswordView.vue'),
      meta: { authFlow: true },
    },
    {
      path: '/verify-email',
      name: 'verify-email',
      component: () => import('@/views/VerifyEmailView.vue'),
      meta: { authFlow: true },
    },
    // Catch-all 404. Kept last so every explicit route above wins first; the greedy
    // `/:pathMatch(.*)*` matches any otherwise-unrouted path (its param holds the
    // segments, if a future view wants to echo the attempted path). Public and
    // lazy-loaded; the view sets `noindex` so soft-404s stay out of the index.
    {
      path: '/:pathMatch(.*)*',
      name: 'not-found',
      component: () => import('@/views/NotFoundView.vue'),
    },
  ],
  // Restore the saved scroll position on back/forward; otherwise start a new page at the
  // top. A query/hash-only change to the SAME path (pagination via router.replace, the
  // ?card= dialog) must NOT scroll — returning false leaves the user's scroll alone.
  scrollBehavior(to, from, savedPosition) {
    if (savedPosition) return savedPosition
    if (to.path === from.path) return false
    // A hash on a NEW page names an element on it — the release calendar's "get a heads-up"
    // button lands on the alert settings' release section — so scroll there, not to the top.
    // vue-router resolves the lazy view before scrolling, and the target is normally static
    // markup (not gated on a query), so the element exists by then. The one exception is the
    // API & apps page's Connected apps card (`#connected-apps`), whose content waits on its
    // query (hidden, or only a loading line, until it answers) — ConnectedAppsManager scrolls
    // itself into view once the answer is laid out.
    if (to.hash) return { el: to.hash, top: 16 }
    return { top: 0 }
  },
})

let restorePromise: Promise<unknown> | null = null
let registrationCompletionPrepared = false

// Throttle for re-attempting a TRANSIENTLY-failed restore (see the guard body):
// at most one retry per window, so a redirect chain (or rapid navigation) can't
// fire a refresh POST per hop while the API is down.
const RESTORE_RETRY_COOLDOWN_MS = 5_000
let restoreRetryAt = 0

// Exported so the router-guard spec can register the real guard on a memory-history router.
export async function authGuard(to: RouteLocationNormalized) {
  const auth = useAuthStore()

  // The completion endpoint replaces the browser's refresh cookie with the new
  // account's session. Do not start (or await) a background restore for a possibly
  // different existing account on this route: those two Set-Cookie responses can
  // otherwise race. The store also invalidates any older in-flight restore's local
  // result and resolves chrome to the signed-out posture while the form is open.
  if (to.name === 'complete-registration') {
    restorePromise = null
    // The token scrub is a same-route router.replace; prepare only once for this
    // continuous visit so that replace cannot invalidate a submit started nearby.
    if (!registrationCompletionPrepared) {
      auth.prepareForRegistrationCompletion()
      registrationCompletionPrepared = true
    }
    return true
  }
  registrationCompletionPrepared = false

  // Kick off the one-time session restore on the first navigation and cache the PROMISE
  // (not a post-await boolean): concurrent initial navigations and every later navigation
  // then share this single restore instead of re-attempting the refresh. tryRestore()
  // uses the httpOnly refresh cookie and never throws.
  //
  // Tradeoff: only BLOCK on it for auth-gated routes. A public route must paint
  // immediately, so its chunk fetch and the session restore race in parallel rather than
  // the restore's RTT stalling every navigation on a high-latency link. The
  // flash-of-protected-UI this await used to prevent is now handled per component via
  // `auth.sessionResolved` (see UserMenu / HomeView / CollectionControls).
  // A restore that failed TRANSIENTLY (offline, a 5xx from the cold prod DB —
  // the refresh cookie may well still be valid) is re-attempted on a later
  // navigation instead of pinning the whole SPA session to one bad boot attempt;
  // re-arming BEFORE the kick-off lets the retried restore rescue THIS
  // navigation. Definitive failures (hard 401: the cookie is gone) stay cached,
  // so signed-out visitors never pay a refresh POST per navigation. Re-arming a
  // still-in-flight restore is harmless — tryRestore() single-flights.
  if (
    restorePromise &&
    !auth.isAuthenticated &&
    auth.restoreRecoverable &&
    Date.now() >= restoreRetryAt
  ) {
    restoreRetryAt = Date.now() + RESTORE_RETRY_COOLDOWN_MS
    restorePromise = null
  }
  restorePromise ??= auth.tryRestore()
  if (to.meta.requiresAuth || to.meta.requiresGuest) {
    await restorePromise
  }

  if (to.meta.requiresAuth && !auth.isAuthenticated) {
    // Remember where they were headed so login can send them back there (or, past
    // `safeInternalPath`'s length bound, say so explicitly — `loginRedirectQuery`).
    return { name: 'login', query: loginRedirectQuery(to.fullPath) }
  }

  if (to.meta.requiresGuest && auth.isAuthenticated) {
    // Already signed in: honour a ?redirect= back to where they came from, else home.
    return safeInternalPath(to.query.redirect) ?? '/'
  }

  return true
}

// The Connected apps card moved from the profile to /integrations; an old
// `/profile#connected-apps` link (bookmarked, or in the wild) follows it there, hash and all.
// Plain /profile (or any other hash) stays. A global guard rather than the profile route's
// `beforeEnter`, which vue-router runs only on entering the route record — so a hash change
// while already on /profile (an edited address bar, back/forward) would never reach it.
// Registered before `authGuard` so a signed-out visitor's login `?redirect=` carries the
// new path, not the old one.
export function redirectLegacyConnectedApps(to: RouteLocationNormalized) {
  if (to.name === 'profile' && to.hash === `#${CONNECTED_APPS_ID}`) {
    return { path: '/integrations', hash: to.hash, replace: true }
  }
  return true
}

router.beforeEach(redirectLegacyConnectedApps)
router.beforeEach(authGuard)

// Recover from a lazy route chunk that went missing after a deploy: hard-navigate to the
// intended URL so a stale tab lands on the latest build instead of a dead click.
reloadOnChunkError(router)

// Remember the previous *page* (ignoring in-page query changes such as the detail modal) for
// the full-page back links — installed here so it sees the very first navigation.
trackPageReferrer(router)

export default router
