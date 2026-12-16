<script setup lang="ts">
import CardImage from '@/components/cards/CardImage.vue'
import ReprintCardLink from '@/components/stats/reprints/ReprintCardLink.vue'
import type { Card } from '@/lib/api'

// One row of a reprint ranking: the printing's thumbnail and name (both linking to it), a
// muted meta line and a right-aligned figure — every section's rows share this layout and
// differ only in what fills the two slots. Not one big anchor, so the meta line may carry
// links of its own (the price gaps link both printings).
defineProps<{ game: string; card: Card }>()
</script>

<template>
  <div class="flex items-center gap-3 py-1.5">
    <ReprintCardLink :game="game" :id="card.id" class="shrink-0" tabindex="-1" aria-hidden="true">
      <CardImage
        :game="game"
        :id="card.id"
        :name="card.name"
        :has-image="card.has_image"
        size="small"
        class="w-10"
      />
    </ReprintCardLink>
    <div class="min-w-0 flex-1">
      <ReprintCardLink
        :game="game"
        :id="card.id"
        class="block truncate text-sm font-medium hover:underline"
        :title="card.name"
      >
        {{ card.name }}
      </ReprintCardLink>
      <p class="text-muted-foreground truncate text-xs tabular-nums">
        <slot name="meta" />
      </p>
    </div>
    <div class="shrink-0 text-right tabular-nums">
      <slot name="value" />
    </div>
  </div>
</template>
