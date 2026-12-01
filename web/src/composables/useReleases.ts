import { computed, type Ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useQuery } from '@tanstack/vue-query'
import { getReleaseCalendar, type ReleaseWindow } from '@/lib/api'
import { PRICED_CATALOG_STALE_MS } from '@/lib/queryClient'
import { useSetsQuery } from '@/composables/useCatalog'
import {
  calendarBounds,
  calendarWindow,
  defaultTopMonth,
  monthQuery,
  resolveTopMonth,
  windowSteps,
} from '@/lib/releases'

/**
 * The release calendar read (issue #679). A PUBLIC catalog endpoint — the same for every
 * visitor — so plain `useQuery`, with the game and the window inside the key so a change
 * refetches. The window is a ref because the reader pages it (`?month=`, see
 * `useReleaseCalendarNav`); each window is month-aligned (see `lib/releases.ts`), so every
 * page of history is one CDN-shareable URL.
 *
 * Priced stale time, not the structural one: the nested sealed products carry live prices.
 */
export function useReleaseCalendarQuery(game: Ref<string>, window: Ref<ReleaseWindow>) {
  const from = computed(() => window.value.from)
  const to = computed(() => window.value.to)
  return useQuery({
    queryKey: ['releases', game, from, to],
    queryFn: ({ signal }) => getReleaseCalendar(game.value, window.value, signal),
    staleTime: PRICED_CATALOG_STALE_MS,
  })
}

/**
 * The calendar's window navigation: `?month=YYYY-MM` names the newest month shown (absent =
 * the default window, so the plain path is unchanged), read reactively so browser back/forward
 * re-window the page. The paging bounds come from the game's cached set list (`['sets', game]`,
 * the entry the set pages already share) — the first dated set's month is as far back as there
 * is anything to show. A malformed or out-of-range param is clamped, never an error; until the
 * set list arrives there is simply no lower bound yet.
 *
 * `today` is the view's own once-read clock, so the window can't drift mid-visit.
 */
export function useReleaseCalendarNav(game: Ref<string>, today: Date) {
  const route = useRoute()
  const router = useRouter()
  const setsQuery = useSetsQuery(game)

  const bounds = computed(() => calendarBounds(setsQuery.data.value?.data, today))
  const top = computed(() => resolveTopMonth(route.query.month, today, bounds.value))
  const window = computed(() => calendarWindow(today, top.value))
  const steps = computed(() => windowSteps(top.value, bounds.value))
  const isDefault = computed(() => top.value === defaultTopMonth(today))

  /** Show the window ending at `month` (`null` = back to the default window). A push, so the
   *  browser's back button walks the reader's own path through the history. */
  function goTo(month: string | null) {
    const query = { ...route.query }
    delete query.month
    void router.push({ query: { ...query, ...(month ? monthQuery(month, today) : {}) } })
  }

  return { bounds, top, window, steps, isDefault, goTo }
}
