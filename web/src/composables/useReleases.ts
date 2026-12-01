import { computed, type Ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useQuery } from '@tanstack/vue-query'
import { getReleaseCalendar, type ReleaseWindow } from '@/lib/api'
import { PRICED_CATALOG_STALE_MS } from '@/lib/queryClient'
import { useSetsQuery } from '@/composables/useCatalog'
import {
  type CalendarEntry,
  calendarBounds,
  calendarWindow,
  defaultTopMonth,
  monthQuery,
  parseMonthParam,
  releaseTypeOptions,
  resolveTopMonth,
  selectedReleaseTypes,
  serialiseTypeParam,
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
 * `enabled` holds the read until the window is final (see `useReleaseCalendarNav`'s `ready`);
 * a held query is still `isPending`, so the page shows its loading row meanwhile.
 */
export function useReleaseCalendarQuery(
  game: Ref<string>,
  window: Ref<ReleaseWindow>,
  enabled?: Ref<boolean>,
) {
  const from = computed(() => window.value.from)
  const to = computed(() => window.value.to)
  return useQuery({
    queryKey: ['releases', game, from, to],
    queryFn: ({ signal }) => getReleaseCalendar(game.value, window.value, signal),
    staleTime: PRICED_CATALOG_STALE_MS,
    enabled: enabled ?? true,
  })
}

/**
 * The calendar's window navigation: `?month=YYYY-MM` names the newest month shown (absent =
 * the default window, so the plain path is unchanged), read reactively so browser back/forward
 * re-window the page. The paging bounds come from the game's cached set list (`['sets', game]`,
 * the entry the set pages already share) — the first dated set's month is as far back as there
 * is anything to show. A malformed or out-of-range param is clamped, never an error; until the
 * set list arrives neither bound is known, so a parsed param is used as-is.
 *
 * `ready` says the window is final: at once for the default window (no param — its window
 * can't move), but for a `?month=` link only once the set list has settled (loaded or failed),
 * so a cold deep link fetches its clamped window once rather than a provisional one first.
 * A failed set list leaves the bounds unknown for good, and the param stands as given.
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
  const ready = computed(
    () => parseMonthParam(route.query.month) === null || !setsQuery.isPending.value,
  )

  /** Show the window ending at `month` (`null` = back to the default window). A push, so the
   *  browser's back button walks the reader's own path through the history. */
  function goTo(month: string | null): Promise<unknown> {
    const query = { ...route.query }
    delete query.month
    return router.push({ query: { ...query, ...(month ? monthQuery(month, today) : {}) } })
  }

  return { bounds, top, window, steps, isDefault, ready, goTo }
}

/**
 * The calendar's release-type filter: `?type=` (comma-separated type keys, absent = every
 * type) read reactively, against the options the loaded window's entries make
 * (`releaseTypeOptions` — the known vocabulary always, so the row is stable while paging).
 * Client-side only: the calendar request, and the CDN entry behind it, never sees the filter.
 *
 * `selected` is writable (a `v-model` target). A write **replaces** the history entry rather
 * than pushing one, so back/forward walk the reader's windows, not every chip they toggled;
 * every other query key — `?month=` included — is kept. The window navigation's `goTo` keeps
 * `?type=` the same way, so the filter survives Older / Newer / jump / the "Upcoming" reset.
 */
export function useReleaseTypeFilter(entries: Ref<readonly CalendarEntry[]>) {
  const route = useRoute()
  const router = useRouter()

  const options = computed(() => releaseTypeOptions(entries.value))
  const selected = computed<string[]>({
    get: () => selectedReleaseTypes(route.query.type, options.value),
    set: (keys) => {
      const query = { ...route.query }
      delete query.type
      const type = serialiseTypeParam(keys, options.value)
      void router.replace({ query: { ...query, ...(type ? { type } : {}) } })
    },
  })
  const active = computed(() => selected.value.length > 0)

  return { options, selected, active }
}
