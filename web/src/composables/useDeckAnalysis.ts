import { keepPreviousData, useQuery, type QueryClient } from '@tanstack/vue-query'
import type { Ref } from 'vue'
import { PRICED_CATALOG_STALE_MS } from '@/lib/queryClient'
import {
  getPreconBracket,
  getPreconGoldfish,
  getPreconLegality,
  getPreconMana,
  getPreconOdds,
  getPreconCombos,
  getPreconRoles,
  getPreconStats,
  getPreconTokens,
  getDeckBracket,
  getDeckCombos,
  getDeckGoldfish,
  getDeckLegality,
  getDeckMana,
  getDeckOdds,
  getDeckPricing,
  getDeckRoles,
  getDeckStats,
  getDeckSuggestions,
  getDeckTokens,
  getPublicDeckBracket,
  getPublicDeckCombos,
  getPublicDeckGoldfish,
  getPublicDeckLegality,
  getPublicDeckMana,
  getPublicDeckOdds,
  getPublicDeckPricing,
  getPublicDeckRoles,
  getPublicDeckStats,
  getPublicDeckTokens,
  type DeckOddsParams,
  type DeckStatsParams,
  type GoldfishParams,
} from '@/lib/api/deckAnalysis'
import type {
  ApiError,
  DeckAnalytics,
  DeckBracketEstimate,
  DeckCombos,
  DeckGroupOdds,
  DeckLegality,
  DeckManaBase,
  DeckPricing,
  DeckRoles,
  DeckSuggestions,
  DeckTokens,
  GoldfishHand,
} from '@/lib/api'
import { useAuthedQuery } from '@/lib/queries'

// ---------- Deck analysis queries (issue #596) ----------
//
// Composition, legality, the estimated Commander bracket, and goldfish, each in an authed
// and a handle-addressed public form — the surface a component is on is fixed at mount, so a
// dual-mode component selects once (`props.handle ? usePublicX() : useX()`), exactly as
// `ProductHoldingSection` does.
//
// Reactive params go INSIDE the query key as refs, so changing the library selection or the
// goldfish's seed/mulligans/draws refetches. That is also what makes the goldfish cheap to
// step through: each state is its own cache entry, so stepping back to a hand you have
// already seen is instant, and it is the same URL a CLI would call.//
// Every one of these keeps its previous response while a new one is in flight
// (`placeholderData: keepPreviousData`). Without it, changing any control blanks `data` for
// the round trip, which tears down the panel the user is mid-click in — a regression the
// pre-server-side version couldn't have, since it computed from props.

// ----- Authed reads (the caller's own deck) -----

/** A deck's composition and draw odds. */
export function useDeckStatsQuery(
  game: Ref<string>,
  deckId: Ref<number>,
  params: Ref<DeckStatsParams>,
  enabled?: Ref<boolean>,
) {
  const options = {
    queryKey: ['deck-stats', game, deckId, params],
    queryFn: (token: string) => getDeckStats(token, game.value, deckId.value, params.value),
    enabled,
    placeholderData: keepPreviousData,
  }
  return useAuthedQuery<DeckAnalytics>(options)
}

/** A deck's group draw odds (issue #763) — the conditions ride the key, so editing one
 * refetches; the curve answers every depth, so the slider never does. */
export function useDeckOddsQuery(
  game: Ref<string>,
  deckId: Ref<number>,
  params: Ref<DeckOddsParams>,
  enabled?: Ref<boolean>,
) {
  const options = {
    queryKey: ['deck-odds', game, deckId, params],
    queryFn: (token: string) => getDeckOdds(token, game.value, deckId.value, params.value),
    enabled,
    placeholderData: keepPreviousData,
  }
  return useAuthedQuery<DeckGroupOdds>(options)
}

/** A deck's legality verdict (`data` is null for an untracked format). */
export function useDeckLegalityQuery(
  game: Ref<string>,
  deckId: Ref<number>,
  enabled?: Ref<boolean>,
) {
  const options = {
    queryKey: ['deck-legality', game, deckId],
    queryFn: (token: string) => getDeckLegality(token, game.value, deckId.value),
    enabled,
  }
  return useAuthedQuery<{ data: DeckLegality | null }>(options)
}

/** A Commander deck's estimated bracket (`data` is null for any other format). */
export function useDeckBracketQuery(
  game: Ref<string>,
  deckId: Ref<number>,
  enabled?: Ref<boolean>,
) {
  const options = {
    queryKey: ['deck-bracket', game, deckId],
    queryFn: (token: string) => getDeckBracket(token, game.value, deckId.value),
    enabled,
  }
  return useAuthedQuery<{ data: DeckBracketEstimate | null }>(options)
}

/** The tokens a deck makes. */
export function useDeckTokensQuery(game: Ref<string>, deckId: Ref<number>, enabled?: Ref<boolean>) {
  const options = {
    queryKey: ['deck-tokens', game, deckId],
    queryFn: (token: string) => getDeckTokens(token, game.value, deckId.value),
    enabled,
    placeholderData: keepPreviousData,
  }
  return useAuthedQuery<DeckTokens>(options)
}

/** The Commander Spellbook combos a deck can assemble, and the ones it is one card short of
 * (issue #683). */
export function useDeckCombosQuery(game: Ref<string>, deckId: Ref<number>, enabled?: Ref<boolean>) {
  const options = {
    queryKey: ['deck-combos', game, deckId],
    queryFn: (token: string) => getDeckCombos(token, game.value, deckId.value),
    enabled,
    placeholderData: keepPreviousData,
  }
  return useAuthedQuery<DeckCombos>(options)
}

/** The deckbuilding role each of a deck's cards fills. Also what the card list's role
 * filter narrows by, so it keeps the previous answer while a refetch is in flight — a
 * blanked `card_roles` would momentarily empty a filtered list. */
export function useDeckRolesQuery(game: Ref<string>, deckId: Ref<number>, enabled?: Ref<boolean>) {
  const options = {
    queryKey: ['deck-roles', game, deckId],
    queryFn: (token: string) => getDeckRoles(token, game.value, deckId.value),
    enabled,
    placeholderData: keepPreviousData,
  }
  return useAuthedQuery<DeckRoles>(options)
}

/** Where a deck's value is: every row priced, its cheapest printing, and the totals. */
export function useDeckPricingQuery(
  game: Ref<string>,
  deckId: Ref<number>,
  enabled?: Ref<boolean>,
) {
  const options = {
    queryKey: ['deck-pricing', game, deckId],
    queryFn: (token: string) => getDeckPricing(token, game.value, deckId.value),
    enabled,
    placeholderData: keepPreviousData,
  }
  return useAuthedQuery<DeckPricing>(options)
}

/** Cards you own that the deck could play (issue #684), most popular first and by role. Its
 * own key family: invalidated by deck writes (through `invalidateDeckAnalysis`) AND by
 * collection writes (through the collection's `invalidate`), since the answer reads both. */
export function useDeckSuggestionsQuery(
  game: Ref<string>,
  deckId: Ref<number>,
  enabled?: Ref<boolean>,
) {
  const options = {
    queryKey: ['deck-suggestions', game, deckId],
    queryFn: (token: string) => getDeckSuggestions(token, game.value, deckId.value),
    enabled,
    placeholderData: keepPreviousData,
  }
  return useAuthedQuery<DeckSuggestions>(options)
}

/** A deck's mana base: pips demanded against sources present, per colour. */
export function useDeckManaQuery(game: Ref<string>, deckId: Ref<number>, enabled?: Ref<boolean>) {
  const options = {
    queryKey: ['deck-mana', game, deckId],
    queryFn: (token: string) => getDeckMana(token, game.value, deckId.value),
    enabled,
    placeholderData: keepPreviousData,
  }
  return useAuthedQuery<DeckManaBase>(options)
}

/** A goldfished hand. */
export function useDeckGoldfishQuery(
  game: Ref<string>,
  deckId: Ref<number>,
  params: Ref<GoldfishParams>,
  enabled?: Ref<boolean>,
) {
  const options = {
    queryKey: ['deck-goldfish', game, deckId, params],
    queryFn: (token: string) => getDeckGoldfish(token, game.value, deckId.value, params.value),
    enabled,
    placeholderData: keepPreviousData,
    // A hand is a pure function of its parameters, so once fetched it can never go stale.
    staleTime: Infinity,
  }
  return useAuthedQuery<GoldfishHand>(options)
}

// ----- Public reads (a deck its owner shared) -----

/** A public deck's composition and draw odds. `retry: false` so a 404 is terminal. */
export function usePublicDeckStatsQuery(
  handle: Ref<string>,
  deckId: Ref<number>,
  params: Ref<DeckStatsParams>,
  enabled?: Ref<boolean>,
) {
  return useQuery<DeckAnalytics, ApiError>({
    queryKey: ['public-deck-stats', handle, deckId, params],
    queryFn: () => getPublicDeckStats(handle.value, deckId.value, params.value),
    enabled,
    retry: false,
    placeholderData: keepPreviousData,
  })
}

/** A public deck's group draw odds — the same answer its owner gets. */
export function usePublicDeckOddsQuery(
  handle: Ref<string>,
  deckId: Ref<number>,
  params: Ref<DeckOddsParams>,
  enabled?: Ref<boolean>,
) {
  return useQuery<DeckGroupOdds, ApiError>({
    queryKey: ['public-deck-odds', handle, deckId, params],
    queryFn: () => getPublicDeckOdds(handle.value, deckId.value, params.value),
    enabled,
    retry: false,
    placeholderData: keepPreviousData,
  })
}

/** A public deck's legality verdict. */
export function usePublicDeckLegalityQuery(
  handle: Ref<string>,
  deckId: Ref<number>,
  enabled?: Ref<boolean>,
) {
  return useQuery<{ data: DeckLegality | null }, ApiError>({
    queryKey: ['public-deck-legality', handle, deckId],
    queryFn: () => getPublicDeckLegality(handle.value, deckId.value),
    enabled,
    retry: false,
  })
}

/** A public deck's estimated bracket. */
export function usePublicDeckBracketQuery(
  handle: Ref<string>,
  deckId: Ref<number>,
  enabled?: Ref<boolean>,
) {
  return useQuery<{ data: DeckBracketEstimate | null }, ApiError>({
    queryKey: ['public-deck-bracket', handle, deckId],
    queryFn: () => getPublicDeckBracket(handle.value, deckId.value),
    enabled,
    retry: false,
  })
}

/** The tokens a public deck makes. */
export function usePublicDeckTokensQuery(
  handle: Ref<string>,
  deckId: Ref<number>,
  enabled?: Ref<boolean>,
) {
  return useQuery<DeckTokens, ApiError>({
    queryKey: ['public-deck-tokens', handle, deckId],
    queryFn: () => getPublicDeckTokens(handle.value, deckId.value),
    enabled,
    retry: false,
    placeholderData: keepPreviousData,
  })
}

/** The combos a public deck can assemble — the same two lists its owner sees. */
export function usePublicDeckCombosQuery(
  handle: Ref<string>,
  deckId: Ref<number>,
  enabled?: Ref<boolean>,
) {
  return useQuery<DeckCombos, ApiError>({
    queryKey: ['public-deck-combos', handle, deckId],
    queryFn: () => getPublicDeckCombos(handle.value, deckId.value),
    enabled,
    retry: false,
    placeholderData: keepPreviousData,
  })
}

/** The roles a public deck's cards fill. */
export function usePublicDeckRolesQuery(
  handle: Ref<string>,
  deckId: Ref<number>,
  enabled?: Ref<boolean>,
) {
  return useQuery<DeckRoles, ApiError>({
    queryKey: ['public-deck-roles', handle, deckId],
    queryFn: () => getPublicDeckRoles(handle.value, deckId.value),
    enabled,
    retry: false,
    placeholderData: keepPreviousData,
  })
}

/** Where a public deck's value is — the same breakdown its owner sees. */
export function usePublicDeckPricingQuery(
  handle: Ref<string>,
  deckId: Ref<number>,
  enabled?: Ref<boolean>,
) {
  return useQuery<DeckPricing, ApiError>({
    queryKey: ['public-deck-pricing', handle, deckId],
    queryFn: () => getPublicDeckPricing(handle.value, deckId.value),
    enabled,
    retry: false,
    placeholderData: keepPreviousData,
  })
}

/** A public deck's mana base. */
export function usePublicDeckManaQuery(
  handle: Ref<string>,
  deckId: Ref<number>,
  enabled?: Ref<boolean>,
) {
  return useQuery<DeckManaBase, ApiError>({
    queryKey: ['public-deck-mana', handle, deckId],
    queryFn: () => getPublicDeckMana(handle.value, deckId.value),
    enabled,
    retry: false,
    placeholderData: keepPreviousData,
  })
}

/** A hand goldfished from a public deck — the same seed deals the same cards as it would
 * for the owner. */
export function usePublicDeckGoldfishQuery(
  handle: Ref<string>,
  deckId: Ref<number>,
  params: Ref<GoldfishParams>,
  enabled?: Ref<boolean>,
) {
  return useQuery<GoldfishHand, ApiError>({
    queryKey: ['public-deck-goldfish', handle, deckId, params],
    queryFn: () => getPublicDeckGoldfish(handle.value, deckId.value, params.value),
    enabled,
    retry: false,
    placeholderData: keepPreviousData,
    staleTime: Infinity,
  })
}

// ----- Invalidation -----

/**
 * Drop a deck's analysis after an edit. Its own key family, because the analysis keys don't
 * sit under `['deck', …]` and would otherwise survive a card change — a deck page showing
 * last edit's mana curve is worse than one that refetches.
 *
 * The goldfish goes too: its cards come from the library, so a card added or removed makes
 * every previously dealt hand for that deck a hand of a deck that no longer exists. So does
 * the bracket: adding one Game Changer is exactly the edit that moves it — and so do the
 * tokens, since the card just added may be the only one that made one, the mana base,
 * since a land swapped is exactly the edit that changes a source count, and the pricing,
 * since a printing swap is precisely the edit that changes what a row costs. So do the
 * roles: an edit is exactly what changes what the deck ramps, draws and removes with — and
 * the card list's role filter reads `card_roles`, so a stale one would narrow to cards the
 * deck no longer holds.
 */
export function invalidateDeckAnalysis(qc: QueryClient, game: string, deckId?: number) {
  const keys =
    deckId === undefined
      ? [
          ['deck-stats', game],
          ['deck-odds', game],
          ['deck-legality', game],
          ['deck-bracket', game],
          ['deck-tokens', game],
          ['deck-combos', game],
          ['deck-mana', game],
          ['deck-roles', game],
          ['deck-goldfish', game],
          ['deck-pricing', game],
          ['deck-suggestions', game],
        ]
      : [
          ['deck-stats', game, deckId],
          ['deck-odds', game, deckId],
          ['deck-legality', game, deckId],
          ['deck-bracket', game, deckId],
          ['deck-tokens', game, deckId],
          ['deck-combos', game, deckId],
          ['deck-mana', game, deckId],
          ['deck-roles', game, deckId],
          ['deck-goldfish', game, deckId],
          ['deck-pricing', game, deckId],
          ['deck-suggestions', game, deckId],
        ]
  for (const queryKey of keys) qc.invalidateQueries({ queryKey })
}

// ----- Preconstructed decks (published catalog decklists) -----
//
// A third address for the same reads. Their own key prefix on purpose: a precon is
// immutable catalog data rebuilt only by the daily sync, so it must NOT be swept by
// `invalidateDeckAnalysis` when an unrelated deck is edited — and a slug would otherwise
// share a key space with a numeric deck id. `staleTime` matches the rest of the precon
// surface for the same reason.

/** A precon's composition and draw odds. */
export function usePreconStatsQuery(
  game: Ref<string>,
  slug: Ref<string>,
  params: Ref<DeckStatsParams>,
  enabled?: Ref<boolean>,
) {
  return useQuery<DeckAnalytics, ApiError>({
    queryKey: ['precon-stats', game, slug, params],
    queryFn: () => getPreconStats(game.value, slug.value, params.value),
    enabled,
    retry: false,
    staleTime: PRICED_CATALOG_STALE_MS,
    placeholderData: keepPreviousData,
  })
}

/** A precon's group draw odds. */
export function usePreconOddsQuery(
  game: Ref<string>,
  slug: Ref<string>,
  params: Ref<DeckOddsParams>,
  enabled?: Ref<boolean>,
) {
  return useQuery<DeckGroupOdds, ApiError>({
    queryKey: ['precon-odds', game, slug, params],
    queryFn: () => getPreconOdds(game.value, slug.value, params.value),
    enabled,
    retry: false,
    staleTime: PRICED_CATALOG_STALE_MS,
    placeholderData: keepPreviousData,
  })
}

/** A precon's legality verdict — `null` for the ~9 in 10 whose type states no format. */
export function usePreconLegalityQuery(
  game: Ref<string>,
  slug: Ref<string>,
  enabled?: Ref<boolean>,
) {
  return useQuery<{ data: DeckLegality | null }, ApiError>({
    queryKey: ['precon-legality', game, slug],
    queryFn: () => getPreconLegality(game.value, slug.value),
    enabled,
    retry: false,
    staleTime: PRICED_CATALOG_STALE_MS,
  })
}

/** A precon's estimated Commander bracket — `null` outside Commander. */
export function usePreconBracketQuery(
  game: Ref<string>,
  slug: Ref<string>,
  enabled?: Ref<boolean>,
) {
  return useQuery<{ data: DeckBracketEstimate | null }, ApiError>({
    queryKey: ['precon-bracket', game, slug],
    queryFn: () => getPreconBracket(game.value, slug.value),
    enabled,
    retry: false,
    staleTime: PRICED_CATALOG_STALE_MS,
  })
}

/** The tokens a published decklist makes. */
export function usePreconTokensQuery(game: Ref<string>, slug: Ref<string>, enabled?: Ref<boolean>) {
  return useQuery<DeckTokens, ApiError>({
    queryKey: ['precon-tokens', game, slug],
    queryFn: () => getPreconTokens(game.value, slug.value),
    enabled,
    retry: false,
    staleTime: PRICED_CATALOG_STALE_MS,
  })
}

/** The combos a published decklist can assemble, and the ones it is one card short of. */
export function usePreconCombosQuery(game: Ref<string>, slug: Ref<string>, enabled?: Ref<boolean>) {
  return useQuery<DeckCombos, ApiError>({
    queryKey: ['precon-combos', game, slug],
    queryFn: () => getPreconCombos(game.value, slug.value),
    enabled,
    retry: false,
    staleTime: PRICED_CATALOG_STALE_MS,
  })
}

/** The roles a published decklist's cards fill. */
export function usePreconRolesQuery(game: Ref<string>, slug: Ref<string>, enabled?: Ref<boolean>) {
  return useQuery<DeckRoles, ApiError>({
    queryKey: ['precon-roles', game, slug],
    queryFn: () => getPreconRoles(game.value, slug.value),
    enabled,
    retry: false,
    staleTime: PRICED_CATALOG_STALE_MS,
  })
}

/** A published decklist's mana base. */
export function usePreconManaQuery(game: Ref<string>, slug: Ref<string>, enabled?: Ref<boolean>) {
  return useQuery<DeckManaBase, ApiError>({
    queryKey: ['precon-mana', game, slug],
    queryFn: () => getPreconMana(game.value, slug.value),
    enabled,
    retry: false,
    staleTime: PRICED_CATALOG_STALE_MS,
  })
}

/** A seeded sample hand from a precon. Not `staleTime`d like its siblings: the hand is a
 *  function of its params, and those change as the player mulligans. */
export function usePreconGoldfishQuery(
  game: Ref<string>,
  slug: Ref<string>,
  params: Ref<GoldfishParams>,
  enabled?: Ref<boolean>,
) {
  return useQuery<GoldfishHand, ApiError>({
    queryKey: ['precon-goldfish', game, slug, params],
    queryFn: () => getPreconGoldfish(game.value, slug.value, params.value),
    enabled,
    retry: false,
    placeholderData: keepPreviousData,
  })
}
