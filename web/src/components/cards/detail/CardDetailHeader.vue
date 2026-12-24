<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import ManaSymbols from '@/components/cards/ManaSymbols.vue'
import { Skeleton } from '@/components/ui/skeleton'
import type { Card } from '@/lib/api'
import { formatReleaseLabel } from '@/lib/releaseDate'

// The card detail's heading: name, mana cost, type line and the at-a-glance chips (set, number,
// rarity, release). A Skeleton stands in while a cache-miss deep link resolves (`card` unset).
const props = defineProps<{ game: string; card?: Card }>()

const isMultiFace = computed(() => (props.card?.faces.length ?? 0) >= 2)

// A future release date reads as "Releases …", a past one as "Released …", so an as-yet-unreleased
// (freshly-previewed) printing shows when it's due rather than claiming it already came out.
const releaseLabel = computed(() => formatReleaseLabel(props.card?.released_at))

// Rarity chip tint over the design system's rarity tokens, echoing the familiar TCG
// rarity metals (uncommon silver, rare gold, mythic ember); anything unrecognised
// falls back to the muted chip.
const RARITY_CHIP_CLASSES: Record<string, string> = {
  common: 'bg-muted text-foreground/80',
  uncommon: 'bg-rarity-uncommon/15 text-rarity-uncommon',
  rare: 'bg-rarity-rare/15 text-rarity-rare',
  mythic: 'bg-rarity-mythic/15 text-rarity-mythic',
}
const rarityChipClass = computed(
  () => RARITY_CHIP_CLASSES[props.card?.rarity ?? ''] ?? 'bg-muted text-foreground/80',
)
</script>

<template>
  <header v-if="card">
    <div class="flex flex-wrap items-start justify-between gap-x-6 gap-y-2">
      <h1 class="min-w-0 text-3xl font-semibold tracking-tight text-balance wrap-anywhere">
        {{ card.name }}
      </h1>
      <p
        v-if="card.mana_cost && !isMultiFace"
        class="bg-muted/50 shrink-0 rounded-lg border px-3 py-1.5 text-lg"
        title="Mana cost"
      >
        <ManaSymbols :text="card.mana_cost" />
      </p>
    </div>
    <div class="mt-2 flex flex-wrap items-center gap-1.5 text-xs font-medium">
      <p v-if="card.type_line" class="text-muted-foreground mr-2 text-base font-normal">
        {{ card.type_line }}
      </p>
      <RouterLink
        :to="`/cards/${game}/sets/${card.set_code}`"
        class="bg-muted/50 hover:bg-muted inline-flex items-center gap-1.5 rounded-md border px-2 py-1 transition-colors"
      >
        {{ card.set_name }}
        <span class="text-muted-foreground">{{ card.set_code.toUpperCase() }}</span>
      </RouterLink>
      <span class="bg-muted/50 inline-flex items-center rounded-md border px-2 py-1 tabular-nums">
        #{{ card.collector_number }}
      </span>
      <span
        v-if="card.rarity"
        class="inline-flex items-center rounded-md px-2 py-1 capitalize"
        :class="rarityChipClass"
      >
        {{ card.rarity }}
      </span>
      <span v-if="releaseLabel" class="text-muted-foreground px-1">
        {{ releaseLabel.label }}
      </span>
    </div>
  </header>
  <div v-else class="space-y-3">
    <Skeleton class="h-9 w-2/3" />
    <Skeleton class="h-5 w-1/2" />
    <Skeleton class="h-6 w-80" />
  </div>
</template>
