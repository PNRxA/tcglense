import { computed, type Ref } from 'vue'
import { useQuery } from '@tanstack/vue-query'
import { getSetStats } from '@/lib/api'
import { PRICED_CATALOG_STALE_MS } from '@/lib/queryClient'
import { hasStats, statSections } from '@/lib/setStats'

/**
 * One set's catalog statistics. A PUBLIC catalog read — the same for every visitor — so plain
 * `useQuery`, with the game and code inside the key as refs so a set→set navigation refetches.
 * Priced stale time: the cost block moves with each price capture. `enabled` lets the panel
 * fetch only once it is opened.
 */
export function useSetStatsQuery(game: Ref<string>, code: Ref<string>, enabled: Ref<boolean>) {
  return useQuery({
    queryKey: ['set-stats', game, code],
    queryFn: ({ signal }) => getSetStats(game.value, code.value, signal),
    staleTime: PRICED_CATALOG_STALE_MS,
    enabled,
  })
}

/**
 * The stats panel's engine: the read (gated on the panel being open) and which of its sections
 * the set has anything to say in.
 */
export function useSetStats(game: Ref<string>, code: Ref<string>, expanded: Ref<boolean>) {
  const query = useSetStatsQuery(game, code, expanded)
  const stats = computed(() => query.data.value)
  const sections = computed(() => (stats.value ? statSections(stats.value) : null))
  const empty = computed(() => stats.value != null && !hasStats(stats.value))
  return { query, stats, sections, empty }
}
