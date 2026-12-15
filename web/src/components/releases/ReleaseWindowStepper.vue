<script setup lang="ts">
import { inject } from 'vue'
import { routeLocationKey, routerKey } from 'vue-router'
import { ChevronLeft, ChevronRight } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { monthLabel, monthQuery } from '@/lib/releases'
import { isPlainLeftClick } from '@/lib/plainClick'

// The release calendar's Older / Newer pair: one whole window per step, each button disabled
// at its bound. Rendered above the month sections (inside the navigator) and again below them,
// so a reader who reaches the oldest month on the page can keep going back without scrolling up.
//
// An enabled step is a real `<a href>` to the current URL with that window's `?month=` (the
// same query `useReleaseCalendarNav().goTo` writes), so crawlers can walk the calendar and a
// modified/middle click opens it in a new tab; a plain left click still emits `go` (the view's
// own push + focus handling). A disabled end stays a disabled `<button>` — never a followable
// link. Without a router (an isolated mount) both stay buttons.
defineProps<{
  /** The newest month of the next-older window, or `null` at the first set's month. */
  older: string | null
  /** The newest month of the next-newer window, or `null` at the latest bound. */
  newer: string | null
}>()

const emit = defineEmits<{ go: [month: string] }>()

const router = inject(routerKey, null)
const route = inject(routeLocationKey, null)

function hrefFor(month: string | null): string | undefined {
  if (!month || !router || !route) return undefined
  const query = { ...route.query }
  delete query.month
  // A fresh clock, not the view's once-read `today`: the two can only disagree across a month
  // boundary mid-visit, where the link then carries an explicit `?month=` for what became the
  // default window — still the same window, so the link stays honest.
  return router.resolve({ path: route.path, query: { ...query, ...monthQuery(month, new Date()) } })
    .href
}

function onClick(event: MouseEvent, month: string | null) {
  if (!month || !isPlainLeftClick(event)) return
  event.preventDefault()
  emit('go', month)
}
</script>

<template>
  <div class="flex items-center gap-2">
    <Button
      variant="outline"
      size="sm"
      :as="hrefFor(older) ? 'a' : 'button'"
      :href="hrefFor(older)"
      :disabled="!older || undefined"
      :aria-label="older ? `Older releases, up to ${monthLabel(older)}` : 'Older releases'"
      data-test="release-older"
      @click="onClick($event, older)"
    >
      <ChevronLeft />
      Older
    </Button>
    <Button
      variant="outline"
      size="sm"
      :as="hrefFor(newer) ? 'a' : 'button'"
      :href="hrefFor(newer)"
      :disabled="!newer || undefined"
      :aria-label="newer ? `Newer releases, up to ${monthLabel(newer)}` : 'Newer releases'"
      data-test="release-newer"
      @click="onClick($event, newer)"
    >
      Newer
      <ChevronRight />
    </Button>
  </div>
</template>
