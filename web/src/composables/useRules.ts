import { computed, type Ref } from 'vue'
import { keepPreviousData, useQuery } from '@tanstack/vue-query'
import { ApiError, getRule, getRules, type RuleEntry } from '@/lib/api'

/** The Comprehensive Rules pages' query hooks (issue #761). Public catalog reads, so plain
 * `useQuery`. The text is vendored into the API and changes only on a deploy, so every
 * query is `staleTime: Infinity` — the same posture as the keyword glossary: nothing to
 * revalidate between releases, and paging back and forth through rules never re-asks. */

/** How many search hits the contents page asks for (the API's cap is 50). */
export const RULES_SEARCH_LIMIT = 25

/** The game's rules: the table of contents always, and — while `q` holds text — the ranked
 * search hits. `q` is the committed (debounced, URL-backed) query. */
export function useRulesQuery(game: Ref<string>, q: Ref<string>) {
  const trimmed = computed(() => q.value.trim())
  const query = useQuery({
    // The refs go INSIDE the key (never `.value`), so a new search or another game
    // refetches. A blank query is the contents-only call, one cache entry per game.
    queryKey: ['rules', game, trimmed],
    queryFn: ({ signal }) =>
      getRules(game.value, { q: trimmed.value, limit: RULES_SEARCH_LIMIT }, signal),
    // Keep the contents (and the last hits) on screen while the next search resolves,
    // rather than flashing back to the loading row on every committed keystroke.
    placeholderData: keepPreviousData,
    staleTime: Infinity,
  })

  const searching = computed(() => trimmed.value.length > 0)
  /** The answer is the *current* query's: `trimmed` rides the key, so anything but
   * `keepPreviousData`'s placeholder answered this very query. Never compared against the
   * server's echoed `query` — JS `trim` and Rust's `str::trim` disagree on a few code points
   * (U+0085, U+FEFF), and such a query would never match its own echo. */
  const current = computed(() => searching.value && !query.isPlaceholderData.value)
  /** The hits for the *current* query — never a previous query's while the new one loads. */
  const hits = computed(() => (current.value ? (query.data.value?.data ?? []) : []))
  /** A rejected query (over 200 characters or 32 words) answers 422 with a reason. */
  const searchError = computed(() => {
    const error = query.error.value
    return error instanceof ApiError && error.status === 422 ? error.message : null
  })

  return {
    query,
    /** The game has no rules (an unknown game, or none vendored): the API's 404. */
    missing: computed(
      () => query.error.value instanceof ApiError && query.error.value.status === 404,
    ),
    searching,
    hits,
    total: computed(() => (current.value ? (query.data.value?.total ?? null) : null)),
    sections: computed(() => query.data.value?.sections ?? []),
    source: computed(() => query.data.value?.source),
    effectiveDate: computed(() => query.data.value?.effective_date),
    searchError,
    /** A new search is in flight while the previous one's results are still shown. */
    updating: computed(() => query.isPlaceholderData.value && query.isFetching.value),
  }
}

/** Indent depth of an entry under the one the page is about: a section's rules sit at 0, a
 * rule's subrules at 0 and their lettered children at 1. */
export function childDepth(entry: RuleEntry, parent: RuleEntry): number {
  const order = ['section', 'rule', 'subrule', 'sub_subrule'] as const
  const below = order.indexOf(parent.kind as (typeof order)[number]) + 1
  return Math.max(0, order.indexOf(entry.kind as (typeof order)[number]) - below)
}

/** One entry's page: the lookup plus the not-found state. */
export function useRuleLookup(game: Ref<string>, number: Ref<string>) {
  const query = useQuery({
    queryKey: ['rule', game, number],
    queryFn: ({ signal }) => getRule(game.value, number.value, signal),
    staleTime: Infinity,
  })

  /** The API's one not-found (unknown game, malformed or unknown number). The page's
   * `noindex` hangs off this, so an unknown number is a soft 404 rather than an indexed
   * page — the same signal the keyword pages give. Any other failure is a retry message. */
  const notFound = computed(
    () => query.error.value instanceof ApiError && query.error.value.status === 404,
  )
  const lookup = computed(() => query.data.value)

  return {
    query,
    lookup,
    notFound,
    rule: computed(() => lookup.value?.rule),
    /** Children indented by level relative to the entry, in document order. */
    children: computed(() => {
      const data = lookup.value
      if (!data) return []
      return data.children.map((child) => ({ entry: child, depth: childDepth(child, data.rule) }))
    }),
  }
}
