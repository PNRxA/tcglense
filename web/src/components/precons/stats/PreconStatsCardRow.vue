<script setup lang="ts">
import CardImage from '@/components/cards/CardImage.vue'
import CardModalLink from '@/components/cards/CardModalLink.vue'
import type { Card } from '@/lib/api'

// One printing in a precon stats list (the staples, the priciest cards): its thumbnail and name
// open the shared card detail modal over the page (`CardModalLink`), with the real card page
// kept as the href for new tabs. The set code and collector number tell two printings of one
// name apart. Callers add a line under the name (default slot) and the figures on the right
// (`aside`).
defineProps<{ game: string; card: Card }>()
</script>

<template>
  <div class="flex items-start gap-3 py-1.5">
    <CardModalLink
      :game="game"
      :id="card.id"
      class="w-10 shrink-0"
      tabindex="-1"
      aria-hidden="true"
    >
      <CardImage
        :game="game"
        :id="card.id"
        :name="card.name"
        :has-image="card.has_image"
        size="small"
      />
    </CardModalLink>
    <div class="min-w-0 flex-1">
      <CardModalLink
        :game="game"
        :id="card.id"
        class="block truncate text-sm font-medium hover:underline"
        :title="card.name"
      >
        {{ card.name }}
      </CardModalLink>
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
