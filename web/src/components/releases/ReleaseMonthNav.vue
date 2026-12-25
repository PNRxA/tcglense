<script setup lang="ts">
import { computed, ref } from 'vue'
import { Check, RotateCcw } from '@lucide/vue'
import ReleaseWindowStepper from '@/components/releases/ReleaseWindowStepper.vue'
import { Button } from '@/components/ui/button'
import { Toggle } from '@/components/ui/toggle'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import {
  WINDOW_MONTHS,
  addMonths,
  jumpToYear,
  monthAnchorId,
  monthLabel,
  navigableMonths,
  navigableYears,
  shortMonthLabel,
  type CalendarMonth,
  type MonthBounds,
} from '@/lib/releases'

// The release calendar's navigator: page the seven-month window back through the catalog's
// history (Older / Newer), jump straight to any month between the first set and the latest
// bound (year + month; the chosen month becomes the top section), return to the default
// window, and hop between the month sections in view. Purely presentational over the
// `lib/releases.ts` helpers — the view owns the route; this only emits where to go. The default
// slot sits between the window controls and the month chips: the view's type filter. Under the
// chips, the "Hide empty months" toggle — the view owns that preference (`v-model:hide-empty`)
// and passes only the months it shows, so a hidden section never has a chip.
const props = defineProps<{
  /** The newest month shown. */
  top: string
  bounds: MonthBounds
  steps: { older: string | null; newer: string | null }
  /** Whether this is the default "what's coming" window (hides the reset). */
  isDefault: boolean
  /** The month sections in view, newest first (empty while they load, or all hidden). */
  months: CalendarMonth[]
  /** Whether a type filter narrows the months' counts (the chips then count matches). */
  filtered?: boolean
  /** Whether the window has loaded — the hide-empty toggle shows from then on, even when it
   *  is hiding every month. */
  loaded?: boolean
  /** How many of the window's months the hide-empty toggle is hiding right now. */
  hiddenMonths?: number
}>()

/** Hide the months with nothing to show — the reader's preference, owned by the view. */
const hideEmpty = defineModel<boolean>('hideEmpty', { default: true })

const hiddenLabel = computed(() => {
  const n = props.hiddenMonths ?? 0
  return n ? `${n} hidden` : ''
})

const emit = defineEmits<{ go: [month: string | null] }>()

// The window's span as the reader sees it — never older than the first set's month, since
// the sections before it aren't shown.
const rangeLabel = computed(() => {
  let oldest = addMonths(props.top, -(WINDOW_MONTHS - 1))
  if (props.bounds.earliest && oldest < props.bounds.earliest) oldest = props.bounds.earliest
  return `${monthLabel(oldest)} – ${monthLabel(props.top)}`
})

const years = computed(() => navigableYears(props.bounds))
const year = computed({
  get: () => props.top.slice(0, 4),
  set: (value: string) => emit('go', jumpToYear(Number(value), props.top, props.bounds)),
})
const monthOptions = computed(() => navigableMonths(Number(year.value), props.bounds))
const month = computed({
  get: () => props.top,
  set: (value: string) => emit('go', value),
})

function prefersReducedMotion(): boolean {
  return window.matchMedia?.('(prefers-reduced-motion: reduce)')?.matches === true
}

// The same in-page jump the deck section nav makes: a smooth scroll to the section, then focus
// on it so the next Tab (and a screen reader) continues from there rather than from the chips.
function scrollToMonth(key: string) {
  const target = document.getElementById(monthAnchorId(key))
  if (!target) return
  target.scrollIntoView?.({ behavior: prefersReducedMotion() ? 'auto' : 'smooth', block: 'start' })
  target.tabIndex = -1
  target.focus({ preventScroll: true })
}

function chipLabel(key: string): string {
  return `${shortMonthLabel(key)} ${key.slice(0, 4)}`
}

// The chip's accessible name starts with exactly what it shows ("Sep 2026 3", WCAG 2.5.3's
// label in name), then says what the number counts and whether it's this month.
function chipName(m: CalendarMonth): string {
  const n = m.entries.length
  const noun = n === 1 ? 'release' : 'releases'
  return `${chipLabel(m.key)} ${n} ${props.filtered ? `matching ${noun}` : noun}${
    m.current ? ', this month' : ''
  }`
}

// Where the view puts focus when the control that moved the window is gone or disabled
// afterwards: the range label, which every window has (focusable by script only, as
// `scrollToMonth` does for the sections).
const rangeEl = ref<HTMLElement | null>(null)
function focusRange() {
  rangeEl.value?.focus({ preventScroll: true })
}
defineExpose({ focusRange })
</script>

<template>
  <nav aria-label="Release calendar months" class="bg-card space-y-3 rounded-xl border p-3">
    <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
      <div class="flex flex-wrap items-center gap-x-3 gap-y-2">
        <ReleaseWindowStepper
          :older="steps.older"
          :newer="steps.newer"
          @go="(m) => emit('go', m)"
        />
        <p
          ref="rangeEl"
          tabindex="-1"
          class="text-sm font-medium outline-none"
          aria-live="polite"
          data-test="release-range"
        >
          {{ rangeLabel }}
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <template v-if="years.length">
          <span
            id="release-jump-label"
            class="text-muted-foreground text-sm xl:w-full xl:text-xs xl:font-medium"
            >Jump to</span
          >
          <Select v-model="year">
            <SelectTrigger
              size="sm"
              class="w-[5.5rem]"
              aria-label="Year"
              aria-describedby="release-jump-label"
              data-test="release-year"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent class="max-h-72">
              <SelectItem v-for="y in years" :key="y" :value="String(y)">{{ y }}</SelectItem>
            </SelectContent>
          </Select>
          <Select v-model="month">
            <SelectTrigger
              size="sm"
              class="w-[6.5rem]"
              aria-label="Month"
              aria-describedby="release-jump-label"
              data-test="release-month"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem v-for="key in monthOptions" :key="key" :value="key">
                {{ shortMonthLabel(key) }}
              </SelectItem>
            </SelectContent>
          </Select>
        </template>
        <Button
          v-if="!isDefault"
          variant="ghost"
          size="sm"
          data-test="release-reset"
          @click="emit('go', null)"
        >
          <RotateCcw />
          Upcoming
        </Button>
      </div>
    </div>

    <slot />

    <!-- The months in view, newest first: an in-page jump to each section. Scrolls sideways
         inside itself at phone width rather than widening the page; in the xl column it is a
         contents list. -->
    <div v-if="months.length" class="flex items-start gap-2 xl:block">
      <span class="text-muted-foreground w-14 shrink-0 pt-1 text-xs font-medium" aria-hidden="true">
        Months
      </span>
      <ul
        class="-mx-1 flex min-w-0 flex-1 gap-1.5 overflow-x-auto px-1 pb-1 xl:mt-1 xl:flex-col xl:gap-1"
        aria-label="Months in view"
      >
        <li v-for="m in months" :key="m.key" class="shrink-0">
          <a
            :href="`#${monthAnchorId(m.key)}`"
            class="hover:bg-accent inline-flex items-center gap-1.5 rounded-md border px-2 py-1 text-xs whitespace-nowrap transition-colors xl:flex xl:justify-between xl:text-sm"
            :class="m.current ? 'border-info/40 bg-info/15 text-info' : 'text-muted-foreground'"
            :aria-current="m.current ? 'date' : undefined"
            :aria-label="chipName(m)"
            @click.prevent="scrollToMonth(m.key)"
          >
            <span class="font-medium" :class="m.current ? '' : 'text-foreground'">
              {{ chipLabel(m.key) }}
            </span>
            <span class="tabular-nums">{{ m.entries.length }}</span>
          </a>
        </li>
      </ul>
    </div>

    <!-- Its own row, under the chips (indented to their column), so it neither crowds the
         sideways-scrolling chip row nor vanishes with it when every month is hidden. The count
         beside it says a gap is a choice, not missing data; the toggle's description reads it. -->
    <div v-if="loaded" class="flex items-center gap-2">
      <span class="w-14 shrink-0 xl:hidden" aria-hidden="true" />
      <div class="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1">
        <Toggle
          v-model="hideEmpty"
          variant="outline"
          size="sm"
          :aria-describedby="hiddenLabel ? 'release-hidden-months' : undefined"
          data-test="release-hide-empty"
          class="data-[state=on]:border-primary data-[state=on]:bg-primary/10 data-[state=on]:text-foreground h-7 min-w-0 gap-1 px-2 text-xs font-normal shadow-none"
        >
          <Check v-if="hideEmpty" class="text-primary size-3" aria-hidden="true" />
          Hide empty months
        </Toggle>
        <span
          v-if="hiddenLabel"
          id="release-hidden-months"
          class="text-muted-foreground text-xs tabular-nums"
          data-test="release-hidden-count"
        >
          {{ hiddenLabel }}
        </span>
      </div>
    </div>
  </nav>
</template>
