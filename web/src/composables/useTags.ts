import { computed, type Ref } from 'vue'
import { keepPreviousData, useQuery } from '@tanstack/vue-query'
import { getCardTags, getTags, type TagKind } from '@/lib/api'
import { STRUCTURAL_CATALOG_STALE_MS } from '@/lib/queryClient'

/** Public Tagger-tag lookups for both vocabularies — art tags (issue #140) and
 * function/oracle tags (issue #760): typed-term suggestions and the whole vocabulary for
 * the advanced-search panel, plus one card's tags for the card page's tag panels. The
 * `kind` is fixed per call site (a component renders one vocabulary), so it is a plain
 * value; it leads every query key, keeping the two vocabularies' caches apart. */

/** Minimum characters before the tag input queries for suggestions. */
export const TAG_MIN_CHARS = 2

/** Tag hints for the panel's tag input. `term` is the (already debounced) text; the
 * query only runs once its trimmed length reaches {@link TAG_MIN_CHARS}. */
export function useTagSuggestions(kind: TagKind, game: Ref<string>, term: Ref<string>) {
  const trimmed = computed(() => term.value.trim())
  const enabled = computed(() => trimmed.value.length >= TAG_MIN_CHARS)
  return useQuery({
    queryKey: ['tags', kind, game, trimmed],
    queryFn: () => getTags(kind, game.value, trimmed.value),
    enabled,
    // Keep the last hints visible while the next keystroke's query resolves.
    placeholderData: keepPreviousData,
    // Tags change at most daily, so a short cache spares a refetch when the user
    // backspaces to a term they just typed.
    staleTime: 60_000,
  })
}

/** The game's whole tag vocabulary (thousands of entries) for the tag-browser dialog.
 * Fetched only while the dialog is open (`enabled`), then kept for the session — the
 * vocabulary changes at most daily. */
export function useTagList(kind: TagKind, game: Ref<string>, enabled: Ref<boolean>) {
  return useQuery({
    queryKey: ['tags-all', kind, game],
    queryFn: () => getTags(kind, game.value),
    enabled,
    staleTime: 60 * 60_000,
  })
}

/** One card's tags, most specific first — the card page's tag panels. Public endpoint,
 * so a plain useQuery; the refs go straight into the queryKey so a card-to-card
 * navigation refetches. Tags move only on the daily sync, so they're structural-cadence
 * data, like the card's rulings. */
export function useCardTags(kind: TagKind, game: Ref<string>, id: Ref<string>) {
  return useQuery({
    queryKey: ['card-tags', kind, game, id],
    queryFn: () => getCardTags(kind, game.value, id.value),
    staleTime: STRUCTURAL_CATALOG_STALE_MS,
  })
}
