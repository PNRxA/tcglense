<script setup lang="ts">
import { computed } from 'vue'
import CardImage from '@/components/cards/CardImage.vue'
import { useDetailModalLink } from '@/composables/useDetailModalLink'
import type { Card } from '@/lib/api'

// One printing in a precon stats list (the staples, the priciest cards): its thumbnail and name
// open the shared card detail modal over the page (`useDetailModalLink`, the browse tiles'
// seam), with the real card page kept as the href for new tabs. The set code and collector
// number tell two printings of one name apart. Callers add a line under the name (default slot)
// and the figures on the right (`aside`).
const props = defineProps<{ game: string; card: Card }>()

const { hrefFor, onActivate, warm } = useDetailModalLink()
const href = computed(() => hrefFor('card', props.game, props.card.id))
const open = (event: MouseEvent) => onActivate(event, 'card', props.game, props.card.id)
</script>

<template>
  <div class="flex items-start gap-3 py-1.5">
    <a
      :href="href"
      class="w-10 shrink-0"
      tabindex="-1"
      aria-hidden="true"
      @click="open"
      @pointerenter="warm('card')"
    >
      <CardImage
        :game="game"
        :id="card.id"
        :name="card.name"
        :has-image="card.has_image"
        size="small"
      />
    </a>
    <div class="min-w-0 flex-1">
      <a
        :href="href"
        class="block truncate text-sm font-medium hover:underline"
        :title="card.name"
        @click="open"
        @pointerenter="warm('card')"
        @focus="warm('card')"
      >
        {{ card.name }}
      </a>
      <p class="text-muted-foreground flex items-center gap-1.5 text-xs">
        <span class="truncate"
          >{{ card.set_code.toUpperCase() }} · #{{ card.collector_number }}</span
        >
        <slot name="meta" />
      </p>
      <slot />
    </div>
    <div v-if="$slots.aside" class="shrink-0 text-right">
      <slot name="aside" />
    </div>
  </div>
</template>
