import { computed, ref, watch, type Ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useQuery } from '@tanstack/vue-query'
import { getArtistStats, type ArtistSort, type ArtistStats } from '@/lib/api'
import { STRUCTURAL_CATALOG_STALE_MS } from '@/lib/queryClient'
import { artistSortQuery, parseArtistSort } from '@/lib/artistStats'

/**
 * The artist-stats read. A PUBLIC catalog endpoint — the same for every visitor — so plain
 * `useQuery`, with the game and ordering inside the key so a change refetches. Structural
 * stale time: the figures move with the catalog (about daily), not with prices. The previous
 * answer is held while the other ordering loads (same game only — another game's figures are
 * never shown under this game's title); the view dims it via `isPlaceholderData`.
 */
export function useArtistStatsQuery(game: Ref<string>, sort: Ref<ArtistSort>) {
  return useQuery(
    computed(() => {
      const current = game.value
      return {
        queryKey: ['artist-stats', current, sort.value] as const,
        queryFn: ({ signal }: { signal: AbortSignal }) =>
          getArtistStats(current, sort.value, signal),
        staleTime: STRUCTURAL_CATALOG_STALE_MS,
        placeholderData: (
          previous: ArtistStats | undefined,
          previousQuery: { queryKey: readonly unknown[] } | undefined,
        ) => (previousQuery?.queryKey[1] === current ? previous : undefined),
      }
    }),
  )
}

/** Rows the leaderboard shows before "Show all". */
export const LEADERBOARD_PREVIEW = 20

/**
 * The page's engine: the URL ordering (`?sort=`, written with `replace` — a view toggle, not a
 * history step), the read it drives, and the leaderboard's "Show all" state (per view, reset
 * when the game or ordering changes).
 */
export function useArtistStats(game: Ref<string>) {
  const route = useRoute()
  const router = useRouter()
  const sort = computed<ArtistSort>({
    get: () => parseArtistSort(route.query),
    set: (value) => {
      if (value === sort.value) return
      void router.replace({ query: artistSortQuery(value, route.query) })
    },
  })
  const query = useArtistStatsQuery(game, sort)
  const data = computed(() => query.data.value ?? null)
  const expanded = ref(false)
  watch([game, sort], () => (expanded.value = false))
  const rows = computed(() => {
    const all = data.value?.artists.rows ?? []
    return expanded.value ? all : all.slice(0, LEADERBOARD_PREVIEW)
  })
  const hiddenRows = computed(() =>
    Math.max(0, (data.value?.artists.rows.length ?? 0) - rows.value.length),
  )
  return { sort, query, data, rows, hiddenRows, expanded }
}
