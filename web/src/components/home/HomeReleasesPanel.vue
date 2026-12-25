<script setup lang="ts">
import { computed, toRef } from 'vue'
import { Bell, CalendarDays } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import HomePanel from '@/components/home/HomePanel.vue'
import { buttonVariants } from '@/components/ui/button'
import { useReleaseCalendarQuery } from '@/composables/useReleases'
import { upcomingReleases } from '@/lib/homeReleases'
import { formatReleaseLabel, parseReleaseDate } from '@/lib/releaseDate'
import { RELEASE_HEADS_UP_PATH, calendarWindow, releasesPath } from '@/lib/releases'

// What's coming next, off the release calendar's own default window — the same request, so
// opening the calendar from here is instant.
const props = defineProps<{ game: string }>()
const SHOWN = 4
const game = toRef(props, 'game')
const today = new Date()
const query = useReleaseCalendarQuery(
  game,
  computed(() => calendarWindow(today)),
)
const releases = computed(() =>
  query.data.value
    ? upcomingReleases(query.data.value, game.value, today, SHOWN).map((release) => {
        const date = parseReleaseDate(release.date)
        return {
          ...release,
          day: date?.toLocaleDateString(undefined, { day: 'numeric' }),
          month: date?.toLocaleDateString(undefined, { month: 'short' }),
          // The drop's sale hour can put "still ahead" on the release day itself; the row is
          // only here because it is upcoming, so the tense is fixed.
          when: formatReleaseLabel(release.date, 'long', { now: -Infinity })?.label,
        }
      })
    : [],
)
</script>

<template>
  <HomePanel
    title="Upcoming releases"
    :to="releasesPath(game)"
    link-label="Release calendar"
    :pending="query.isPending.value"
    :error="query.isError.value && !query.data.value ? 'Couldn\'t load releases.' : null"
    :rows="3"
    @retry="query.refetch()"
  >
    <ul v-if="releases.length" class="divide-y">
      <li v-for="release in releases" :key="release.key">
        <RouterLink
          :to="release.to"
          class="group focus-visible:ring-ring/50 flex items-center gap-3 rounded-sm py-2.5 outline-none focus-visible:ring-3"
        >
          <span
            class="bg-muted flex size-11 shrink-0 flex-col items-center justify-center rounded-lg"
            aria-hidden="true"
          >
            <span class="text-sm leading-none font-semibold tabular-nums">{{ release.day }}</span>
            <span class="text-muted-foreground mt-1 text-[0.65rem] leading-none">
              {{ release.month }}
            </span>
          </span>
          <span class="min-w-0">
            <span class="block truncate text-sm font-medium group-hover:underline">
              {{ release.name }}
            </span>
            <span class="text-muted-foreground block text-xs">{{ release.when }}</span>
          </span>
        </RouterLink>
      </li>
    </ul>
    <div v-else class="flex flex-1 flex-col items-start justify-center gap-3 py-6">
      <span class="bg-muted flex size-11 items-center justify-center rounded-lg" aria-hidden="true">
        <CalendarDays class="text-muted-foreground size-5" />
      </span>
      <p class="text-muted-foreground text-sm">
        Nothing with a release date in the next few months.
      </p>
    </div>
    <div class="mt-auto flex items-center justify-between gap-2 border-t pt-3">
      <p class="text-muted-foreground text-sm">Get a heads-up the day before</p>
      <RouterLink
        :to="RELEASE_HEADS_UP_PATH"
        :class="buttonVariants({ variant: 'outline', size: 'sm' })"
        class="min-h-11 shrink-0 md:min-h-8"
        aria-label="Set up release heads-ups"
      >
        <Bell aria-hidden="true" />
        Set up
      </RouterLink>
    </div>
  </HomePanel>
</template>
