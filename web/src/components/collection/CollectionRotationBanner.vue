<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import { CalendarClock } from '@lucide/vue'
import { buttonVariants } from '@/components/ui/button'
import { useCollectionRotationQuery } from '@/composables/useCollection'
import { useCurrency } from '@/composables/useCurrency'
import {
  collectionRotationFigures,
  collectionRotationHeadline,
  leavingStandardLocation,
  rotationSetNames,
} from '@/lib/rotation'

// The owner's cards that are about to leave Standard, at the top of the collection landing.
// Draws nothing at all while the answer is on its way, when it fails, or when it is null (no
// rotation coming up, or nothing owned leaves), so it is only ever here when it has news.
const props = defineProps<{ game: string }>()

const money = useCurrency()
const query = useCollectionRotationQuery(toRef(props, 'game'))
const rotation = computed(() => query.data.value?.data ?? null)
</script>

<template>
  <section
    v-if="rotation"
    aria-label="Standard rotation"
    class="border-warning/40 bg-warning/10 mb-4 flex flex-col gap-3 rounded-xl border p-4 text-sm sm:flex-row sm:items-center"
  >
    <div class="flex min-w-0 flex-1 items-start gap-2">
      <CalendarClock class="text-warning mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div class="min-w-0">
        <h2 class="font-semibold">{{ collectionRotationHeadline(rotation) }}</h2>
        <p class="mt-0.5 tabular-nums">
          {{ collectionRotationFigures(rotation, money.formatUsd(rotation.value_usd)) }}
        </p>
        <p v-if="rotation.sets.length" class="text-muted-foreground mt-0.5">
          Sets leaving: {{ rotationSetNames(rotation.sets) }}.
        </p>
      </div>
    </div>
    <RouterLink
      :to="leavingStandardLocation(game)"
      class="shrink-0"
      :class="buttonVariants({ variant: 'outline', size: 'sm' })"
    >
      See these cards
    </RouterLink>
  </section>
</template>
