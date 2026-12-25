<script setup lang="ts">
import { useId } from 'vue'
import { ArrowRight } from '@lucide/vue'
import { RouterLink, type RouteLocationRaw } from 'vue-router'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'

// One block of Home, signed in or out: a titled card whose loading and error states stand in for its
// body, so every block looks the same while it waits and fails on its own. `rows` shapes the
// skeleton like the list to come; the `loading` slot replaces it where a list is the wrong shape.
withDefaults(
  defineProps<{
    title: string
    /** The block's full page. */
    to?: RouteLocationRaw
    linkLabel?: string
    pending?: boolean
    /** What went wrong, when it did; the block then offers a retry. */
    error?: string | null
    rows?: number
  }>(),
  { to: undefined, linkLabel: undefined, pending: false, error: null, rows: 4 },
)
const emit = defineEmits<{ retry: [] }>()
const headingId = useId()
</script>

<template>
  <section
    :aria-labelledby="headingId"
    class="bg-card text-card-foreground flex min-w-0 flex-col rounded-xl border p-4 shadow-sm sm:p-5"
  >
    <div class="mb-3 flex min-h-8 flex-wrap items-center justify-between gap-x-4">
      <h2 :id="headingId" class="text-base font-semibold">{{ title }}</h2>
      <RouterLink
        v-if="to && linkLabel"
        :to="to"
        class="text-primary focus-visible:ring-ring/50 inline-flex min-h-11 items-center gap-1 rounded-sm text-sm font-medium underline-offset-4 outline-none hover:underline focus-visible:ring-3 md:min-h-8"
      >
        {{ linkLabel }}
        <ArrowRight class="size-4" aria-hidden="true" />
      </RouterLink>
    </div>

    <div v-if="pending">
      <p class="sr-only" role="status">Loading {{ title.toLowerCase() }}…</p>
      <slot name="loading">
        <div class="space-y-3" aria-hidden="true">
          <Skeleton v-for="row in rows" :key="row" class="h-14 w-full" />
        </div>
      </slot>
    </div>
    <div v-else-if="error" role="alert" class="flex flex-wrap items-center gap-3 py-6 text-sm">
      <p class="text-muted-foreground">{{ error }}</p>
      <Button variant="outline" size="sm" class="min-h-11 md:min-h-8" @click="emit('retry')">
        Try again
      </Button>
    </div>
    <slot v-else />
  </section>
</template>
