import { computed, ref, watch, type Ref } from 'vue'
import { useQuery } from '@tanstack/vue-query'
import { getCommanderLandscape } from '@/lib/api'
import { identityKey, totalByYear } from '@/lib/commanderStats'
import { STRUCTURAL_CATALOG_STALE_MS } from '@/lib/queryClient'

/**
 * The commander-landscape read. A PUBLIC catalog endpoint — the same for every visitor — so
 * plain `useQuery`, with the game inside the key as a ref so a game change refetches. Nothing
 * in it is a price (it turns over with the daily card sync and combo import), so it takes the
 * structural catalog stale time.
 */
export function useCommanderLandscapeQuery(game: Ref<string>) {
  return useQuery({
    queryKey: ['commander-stats', game],
    queryFn: ({ signal }) => getCommanderLandscape(game.value, signal),
    staleTime: STRUCTURAL_CATALOG_STALE_MS,
  })
}

/**
 * The page's engine: the read, plus which identity the reader has picked (a view toggle —
 * per-visit, not in the URL; cleared when the game changes). The growth chart and the
 * popular-commanders panel follow the pick: the chosen identity's new commanders per year and
 * its top EDHREC-ranked commanders, or — with none picked — every identity summed, and each
 * identity's single most popular commander.
 */
export function useCommanderLandscape(game: Ref<string>) {
  const query = useCommanderLandscapeQuery(game)
  const data = computed(() => query.data.value ?? null)
  const commanders = computed(() => data.value?.commanders ?? null)
  const identities = computed(() => commanders.value?.identities ?? [])
  const years = computed(() => commanders.value?.years ?? [])

  const selectedKey = ref<string | null>(null)
  watch(game, () => (selectedKey.value = null))
  const selected = computed(
    () => identities.value.find((row) => identityKey(row.identity) === selectedKey.value) ?? null,
  )

  /** New commanders per year for the chart: the pick's, else every identity's. */
  const growth = computed(() =>
    selected.value ? selected.value.by_year : totalByYear(identities.value, years.value.length),
  )
  /** The largest identity, the identity bars' scale. */
  const maxCount = computed(() => Math.max(0, ...identities.value.map((row) => row.count)))
  /** With nothing picked: each identity's most popular commander, best rank first. */
  const topPerIdentity = computed(() =>
    identities.value
      .flatMap((row) =>
        row.popular[0] ? [{ identity: row.identity, commander: row.popular[0] }] : [],
      )
      .sort((a, b) => a.commander.edhrec_rank - b.commander.edhrec_rank),
  )

  return {
    query,
    data,
    commanders,
    identities,
    years,
    selectedKey,
    selected,
    growth,
    maxCount,
    topPerIdentity,
  }
}
