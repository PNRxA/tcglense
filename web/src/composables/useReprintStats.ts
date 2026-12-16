import type { Ref } from 'vue'
import { useQuery } from '@tanstack/vue-query'
import { getReprintStats } from '@/lib/api'
import { PRICED_CATALOG_STALE_MS } from '@/lib/queryClient'

/**
 * The reprint watch read. A PUBLIC catalog endpoint — the same for every visitor — so plain
 * `useQuery`, with the game inside the key as a ref so a game change refetches. Priced stale
 * time, like the market trends: the body is recomputed with each price update.
 */
export function useReprintStats(game: Ref<string>) {
  return useQuery({
    queryKey: ['reprint-stats', game] as const,
    queryFn: ({ signal }) => getReprintStats(game.value, signal),
    staleTime: PRICED_CATALOG_STALE_MS,
  })
}
