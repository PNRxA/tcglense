<script setup lang="ts">
import { useId } from 'vue'
import { ArrowRight } from '@lucide/vue'
import { RouterLink, type RouteLocationRaw } from 'vue-router'
import { Skeleton } from '@/components/ui/skeleton'

// One feature on the signed-out Home: HomePanel's frame and header, a line of copy, and a tinted
// stage that runs to the tile's edges with a decorative mock (the `demo` slot, hidden from
// assistive tech — nothing in it may be focusable). The stage takes whatever height the row
// leaves, and tiles side by side share their rows (subgrid), so stages start and end level. The link covers the tile.
withDefaults(
  defineProps<{
    title: string
    body: string
    to: RouteLocationRaw
    linkLabel: string
    /** Hold the link's place: it depends on a session that is still being restored. */
    pending?: boolean
    /** Copy beside the stage from `xl`, for a tile that takes the whole row. */
    wide?: boolean
  }>(),
  { pending: false, wide: false },
)
const headingId = useId()
</script>

<template>
  <article
    :aria-labelledby="headingId"
    class="bg-card text-card-foreground hover:border-ring/60 relative flex min-w-0 flex-col overflow-hidden rounded-xl border shadow-sm transition-colors"
    :class="
      wide
        ? 'xl:grid xl:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]'
        : 'md:row-span-2 md:grid md:grid-cols-1 md:grid-rows-subgrid md:gap-0'
    "
  >
    <div class="p-4 sm:p-5">
      <div class="flex min-h-8 flex-wrap items-center justify-between gap-x-4">
        <h3 :id="headingId" class="text-base font-semibold">{{ title }}</h3>
        <Skeleton v-if="pending" class="h-5 w-24" />
        <RouterLink
          v-else
          :to="to"
          class="text-primary focus-visible:after:ring-ring/50 inline-flex min-h-8 items-center gap-1 text-sm font-medium underline-offset-4 outline-none after:absolute after:inset-0 after:rounded-xl hover:underline focus-visible:after:ring-3 focus-visible:after:ring-inset"
        >
          {{ linkLabel }}
          <ArrowRight class="size-4" aria-hidden="true" />
        </RouterLink>
      </div>
      <p class="text-muted-foreground mt-1 max-w-prose text-sm text-pretty">{{ body }}</p>
    </div>
    <div
      class="bg-muted/40 flex flex-1 flex-col justify-center border-t p-4 sm:p-5"
      :class="wide ? 'xl:border-t-0 xl:border-l' : ''"
      aria-hidden="true"
    >
      <slot name="demo" />
    </div>
  </article>
</template>
