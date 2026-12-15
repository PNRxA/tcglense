<script setup lang="ts">
import { computed, ref, useId } from 'vue'
import ManaSymbols from '@/components/cards/ManaSymbols.vue'
import type { DraftCardView } from '@/lib/api'
import { groupPicks, type PickGrouping } from '@/lib/draft'

// Your picks so far, grouped by colour or by mana value with a count per group — a pool read
// like a deck list rather than a pick log. Names, not images: it sits beside the pack and has
// to stay scannable at forty-five cards.
const props = withDefaults(
  defineProps<{ picks: DraftCardView[]; title?: string; empty?: string }>(),
  { title: 'Your picks', empty: 'Nothing picked yet — your first pick lands here.' },
)

const headingId = useId()
const grouping = ref<PickGrouping>('color')
const groups = computed(() => groupPicks(props.picks, grouping.value))
const OPTIONS: { value: PickGrouping; label: string }[] = [
  { value: 'color', label: 'Colour' },
  { value: 'cmc', label: 'Mana value' },
]
</script>

<template>
  <section class="bg-card rounded-xl border p-4" :aria-labelledby="headingId">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <h2 :id="headingId" class="text-sm font-medium">
        {{ title }} <span class="text-muted-foreground font-normal">· {{ picks.length }}</span>
      </h2>
      <div class="bg-muted inline-flex rounded-md p-0.5 text-xs" role="group" aria-label="Group by">
        <button
          v-for="option in OPTIONS"
          :key="option.value"
          type="button"
          class="focus-visible:ring-ring/50 rounded px-2 py-1 outline-none focus-visible:ring-2"
          :class="
            grouping === option.value
              ? 'bg-background text-foreground shadow-sm'
              : 'text-muted-foreground'
          "
          :aria-pressed="grouping === option.value"
          @click="grouping = option.value"
        >
          {{ option.label }}
        </button>
      </div>
    </div>

    <p v-if="!picks.length" class="text-muted-foreground mt-3 text-sm">
      {{ empty }}
    </p>
    <div v-else class="mt-3 space-y-3">
      <div v-for="group in groups" :key="group.key">
        <h3 class="text-muted-foreground mb-1 flex justify-between text-xs font-medium">
          <span>{{ group.label }}</span>
          <span class="tabular-nums">{{ group.cards.length }}</span>
        </h3>
        <ul class="space-y-0.5 text-sm">
          <li
            v-for="entry in group.cards"
            :key="entry.index"
            class="flex items-center justify-between gap-2"
          >
            <span class="min-w-0 truncate">
              {{ entry.view.card.name }}
              <span
                v-if="entry.view.foil"
                class="bg-foil/15 text-foil ml-1 rounded px-1 text-[0.6rem] font-semibold tracking-wide uppercase"
                >Foil</span
              >
            </span>
            <ManaSymbols
              v-if="entry.view.card.mana_cost"
              :text="entry.view.card.mana_cost"
              class="shrink-0 text-xs"
            />
          </li>
        </ul>
      </div>
    </div>
  </section>
</template>
