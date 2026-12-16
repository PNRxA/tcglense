import { computed, type Ref } from 'vue'
import { useLifePlayStatsQuery } from '@/composables/useLifeCounter'
import {
  breakdownRows,
  formatLabel,
  hasPlayStats,
  lossCauseRows,
  monthBars,
  podLabel,
} from '@/lib/lifePlayStats'

/**
 * The play-stats page's engine: the one authed read plus the shapes its sections render. Nothing
 * is re-derived — the server owns every number; this only labels and arranges them.
 */
export function useLifePlayStats(game: Ref<string>, enabled?: Ref<boolean>) {
  const query = useLifePlayStatsQuery(game, enabled)
  const stats = computed(() => (hasPlayStats(query.data.value) ? query.data.value : null))
  const isEmpty = computed(() => !!query.data.value && !stats.value)

  const months = computed(() => (stats.value ? monthBars(stats.value) : []))
  const breakdowns = computed(() => (stats.value ? breakdownRows(stats.value) : null))
  const lossCauses = computed(() => (stats.value ? lossCauseRows(stats.value) : []))
  const podSizes = computed(() =>
    (stats.value?.tracked.by_pod_size ?? []).map((row) => ({
      key: String(row.players),
      label: podLabel(row.players),
      count: row.games,
    })),
  )
  const formats = computed(() =>
    (stats.value?.tracked.by_format ?? []).map((row) => ({
      key: row.format ?? '',
      label: formatLabel(row.format),
      count: row.games,
    })),
  )

  return {
    isPending: query.isPending,
    isError: query.isError,
    stats,
    isEmpty,
    months,
    breakdowns,
    lossCauses,
    podSizes,
    formats,
  }
}
