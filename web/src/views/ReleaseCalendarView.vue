<script setup lang="ts">
import { computed, nextTick, ref, toRef } from 'vue'
import { Bell, CalendarDays } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import ReleaseGroupItems from '@/components/releases/ReleaseGroupItems.vue'
import ReleaseMonthNav from '@/components/releases/ReleaseMonthNav.vue'
import ReleaseTypeFilter from '@/components/releases/ReleaseTypeFilter.vue'
import ReleaseWindowStepper from '@/components/releases/ReleaseWindowStepper.vue'
import { Button, buttonVariants } from '@/components/ui/button'
import { useGameName, useUnknownGame } from '@/composables/useCatalog'
import {
  useReleaseCalendarNav,
  useReleaseCalendarQuery,
  useReleaseTypeFilter,
} from '@/composables/useReleases'
import {
  RELEASE_HEADS_UP_PATH,
  calendarMonths,
  filterCalendarMonths,
  isUpcoming,
  monthAnchorId,
  monthCountLabel,
  releaseCountLabel,
  visibleCalendarMonths,
} from '@/lib/releases'
import { pageMetaOptions, releasesPageMeta } from '@/lib/pageMeta'
import { usePageMeta } from '@/lib/seo'
import { useReleaseCalendarStore } from '@/stores/releaseCalendar'

// The release calendar (issue #679): the page behind the release heads-ups. Month sections,
// newest first, of what's coming and what landed — each split into its sets (with the decks
// and sealed products they ship) and its Secret Lair releases — each entry linking to the page
// it already has, with one button to the alert settings for anyone who'd rather be told the day
// before. The reader can page the window back to the game's first set (`?month=`) and narrow
// it to release types (`?type=`, filtered client-side over the loaded window). Months with
// nothing to show are hidden by default — a per-viewer display preference (the navigator's
// "Hide empty months" toggle, kept in localStorage), so it never touches the URL or the request;
// turned off, an empty month renders as a fact ("nothing in the catalog yet").
//
// A fact page: every date is the catalog's own (`card_sets.released_at`, a drop's cards, a
// product's contents) and the API lists exactly what the heads-ups would notify about, so the
// two can't disagree. The one thing that isn't a catalog date is a Secret Lair drop's sale
// countdown — Wizards' *usual* queue and sale times, applied by the API and worded as such.
// Public, like the rest of the catalog — nothing per-user rides the read.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const gameName = useGameName(game)

// Two clocks, both read at setup. `today` keys the window and the month sections and never
// moves (each window is month-aligned so its request URL is the same for every visitor — see
// `calendarWindow`; `?month=` moves it, and the query follows). `tenseAt` keys everything that
// reads tense — the chips, the Secret Lair sale grouping and the header's upcoming count — and
// moves only when a sale countdown reports its start, never per tick, so nothing flips or
// re-flows under the reader except at the moment the countdown itself ends.
const today = new Date()
const nav = useReleaseCalendarNav(game, today)
// Held for a `?month=` deep link until the set list settles (`nav.ready`), so the first
// request is already the clamped window.
const query = useReleaseCalendarQuery(game, nav.window, nav.ready)
const tenseAt = ref(Date.now())

const allMonths = computed(() =>
  query.data.value ? calendarMonths(query.data.value, today, nav.bounds.value.earliest) : [],
)
const allEntries = computed(() => allMonths.value.flatMap((month) => month.entries))
// Everything below the filter — sections, groups, month counts, chips, the header — reads the
// filtered months; only the type options count the whole window. Every count is of entries
// (one per drop); the sale-group fold happens last, per group, in `ReleaseGroupItems`.
const types = useReleaseTypeFilter(allEntries)
const months = computed(() => filterCalendarMonths(allMonths.value, types.selected.value))
const entries = computed(() => months.value.flatMap((month) => month.entries))
// Then, last, the reader's hide-empty preference: what the sections *and* the navigator's chips
// render (a chip scrolls to a section, so a hidden one has none). The header counts above read
// `months`, which hiding an empty month can't change anyway.
const prefs = useReleaseCalendarStore()
const hideEmpty = computed({
  get: () => prefs.hideEmpty,
  set: (value: boolean) => prefs.setHideEmpty(value),
})
const shownMonths = computed(() => visibleCalendarMonths(months.value, hideEmpty.value))
const hiddenMonths = computed(() => months.value.length - shownMonths.value.length)

// The all-hidden state's "Show empty months" unmounts itself; focus moves to the first section
// it reveals rather than falling back to the page.
async function showEmptyMonths() {
  hideEmpty.value = false
  await nextTick()
  const first = shownMonths.value[0]
  const section = first && document.getElementById(monthAnchorId(first.key))
  if (!section) return
  section.tabIndex = -1
  section.focus({ preventScroll: true })
}
const upcomingCount = computed(() => {
  const at = new Date(tenseAt.value)
  return entries.value.filter((entry) => isUpcoming(entry, at)).length
})

// Paging from the bottom of a long page would otherwise leave the reader staring at the new
// window's oldest month: bring the navigator back into view whenever it has scrolled away.
// And a keyboard reader's focus must survive the move: the bottom stepper unmounts while the
// new window loads, the reset hides itself, and a top step can disable the very button pressed
// — so when the control that fired is gone or disabled afterwards, focus moves to the
// navigator's range label. A top button still present and enabled keeps it (press Older again).
const navEl = ref<HTMLElement | null>(null)
const monthNav = ref<InstanceType<typeof ReleaseMonthNav> | null>(null)
async function navigate(month: string | null) {
  const active = document.activeElement
  const done = nav.goTo(month)
  if (navEl.value && navEl.value.getBoundingClientRect().top < 0) {
    navEl.value.scrollIntoView?.({ block: 'start' })
  }
  await done
  await nextTick()
  if (!(active instanceof HTMLElement) || active === document.body) return
  const lost =
    !active.isConnected ||
    (active instanceof HTMLButtonElement && active.disabled) ||
    document.activeElement === document.body
  if (lost) monthNav.value?.focusRange()
}

// lib/pageMeta.ts, which the API mirrors when it serves this URL's HTML. A game the registry
// doesn't have is a soft 404 (`noindex`, no canonical), matching the API's real 404.
const unknownGame = useUnknownGame(game)
usePageMeta(pageMetaOptions(() => releasesPageMeta(game.value, gameName.value, unknownGame.value)))
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageBreadcrumbs :items="[{ label: 'Releases', to: '/releases' }, { label: gameName }]" />

    <header class="mb-5 flex flex-wrap items-start justify-between gap-x-6 gap-y-3 xl:flex-nowrap">
      <div class="min-w-0 max-w-3xl">
        <h1 class="flex items-center gap-2 text-2xl font-semibold tracking-tight sm:text-3xl">
          <CalendarDays class="size-6 shrink-0 sm:size-7" />
          {{ gameName }} release calendar
        </h1>
        <p class="text-muted-foreground mt-1 text-sm text-pretty">
          What's coming and what landed, month by month: sets with the decks and sealed products
          they ship, and Secret Lair drops. Dates are the catalog's own; Secret Lair queue and sale
          times follow Wizards' usual schedule.
        </p>
        <p
          v-if="query.data.value"
          class="text-muted-foreground mt-1 text-sm"
          data-test="release-summary"
        >
          {{ releaseCountLabel(entries.length, allEntries.length, types.active.value) }}
          <template v-if="upcomingCount"> · {{ upcomingCount }} upcoming</template>
        </p>
      </div>
      <div class="flex shrink-0 flex-col items-start gap-1 xl:items-end">
        <!-- The bridge to the subscription this page is the face of. Signed out, the route
             prompts for sign-in and returns here — the button doesn't second-guess it. -->
        <RouterLink :to="RELEASE_HEADS_UP_PATH" :class="buttonVariants({ variant: 'default' })">
          <Bell />
          Get a heads-up
        </RouterLink>
        <p class="text-muted-foreground text-xs">A notification the day before a release.</p>
      </div>
    </header>

    <!-- xl and up: the navigator is a column of its own that stays in view beside the months.
      `navEl` is the whole region, since a stuck navigator never reads as scrolled away. -->
    <div
      ref="navEl"
      class="scroll-mt-4 xl:grid xl:grid-cols-[17rem_minmax(0,1fr)] xl:items-start xl:gap-8"
    >
      <ReleaseMonthNav
        ref="monthNav"
        :top="nav.top.value"
        :bounds="nav.bounds.value"
        :steps="nav.steps.value"
        :is-default="nav.isDefault.value"
        v-model:hide-empty="hideEmpty"
        :months="shownMonths"
        :filtered="types.active.value"
        :loaded="!!query.data.value"
        :hidden-months="hiddenMonths"
        class="mb-6 xl:sticky xl:top-safe-4 xl:mb-0 xl:max-h-[calc(100dvh-2rem-var(--safe-top)-var(--safe-bottom))] xl:overflow-y-auto"
        @go="navigate"
      >
        <ReleaseTypeFilter
          v-model="types.selected.value"
          :options="types.options.value"
          :counted="!!query.data.value"
        />
      </ReleaseMonthNav>

      <div class="min-w-0">
        <LoadingRow v-if="query.isPending.value" label="Loading releases…" />
        <p v-else-if="query.isError.value" class="text-destructive py-12">
          Couldn't load the release calendar. Please retry.
        </p>

        <template v-else>
          <!-- Every month of the window hidden as empty: say so rather than leave a blank page. -->
          <div
            v-if="!shownMonths.length && hiddenMonths"
            class="text-muted-foreground flex flex-wrap items-center gap-x-3 gap-y-2 py-12 text-sm"
            data-test="release-all-hidden"
          >
            <p>
              {{
                types.active.value
                  ? 'No matching releases in these months.'
                  : 'No releases in these months.'
              }}
            </p>
            <Button
              variant="outline"
              size="sm"
              data-test="release-show-empty"
              @click="showEmptyMonths"
            >
              Show empty months
            </Button>
          </div>
          <div v-else class="space-y-8">
            <section
              v-for="month in shownMonths"
              :id="monthAnchorId(month.key)"
              :key="month.key"
              :aria-label="month.label"
              class="scroll-mt-4 outline-none"
            >
              <div class="mb-3 flex flex-wrap items-baseline gap-x-2 gap-y-1 border-b pb-2">
                <h2 class="text-xl font-semibold tracking-tight">{{ month.label }}</h2>
                <span
                  v-if="month.current"
                  class="bg-info/15 text-info rounded-md px-1.5 py-0.5 text-xs"
                >
                  This month
                </span>
                <span v-if="month.entries.length" class="text-muted-foreground text-sm">
                  {{ monthCountLabel(month) }}
                </span>
              </div>
              <p
                v-if="!month.entries.length && month.hidden"
                class="text-muted-foreground py-2 text-sm"
              >
                No matching releases this month.
              </p>
              <p v-else-if="!month.entries.length" class="text-muted-foreground py-2 text-sm">
                Nothing in the catalog for this month yet.
              </p>
              <div v-else class="space-y-6">
                <div
                  v-for="group in month.groups"
                  :key="group.kind"
                  :data-group="group.kind"
                  class="grid grid-cols-1 items-start gap-3 2xl:grid-cols-2"
                >
                  <h3
                    class="2xl:col-span-2 text-muted-foreground text-xs font-medium tracking-wide uppercase"
                  >
                    {{ group.label }}
                    <span class="tabular-nums">· {{ group.entries.length }}</span>
                  </h3>
                  <ReleaseGroupItems
                    :game="game"
                    :entries="group.entries"
                    :tense-at="tenseAt"
                    @started="tenseAt = Date.now()"
                  />
                </div>
              </div>
            </section>
          </div>

          <div class="mt-10 flex justify-center border-t pt-6">
            <ReleaseWindowStepper
              :older="nav.steps.value.older"
              :newer="nav.steps.value.newer"
              @go="navigate"
            />
          </div>
        </template>
      </div>
    </div>
  </div>
</template>
