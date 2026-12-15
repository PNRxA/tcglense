<script setup lang="ts">
import BinderPocket from '@/components/binder/BinderPocket.vue'
import type { BinderPage as BinderPageModel } from '@/composables/useBinder'

// One binder page: nine pockets in a 3×3 grid on a card-stock page, its number at the foot.
// `side` rounds the outer edge and leaves the spine edge square, like a page in the rings; a
// page with no number is the blank right-hand page of a final spread.
defineProps<{ game: string; page: BinderPageModel; side: 'left' | 'right' | 'single' }>()
</script>

<template>
  <section
    class="bg-card flex flex-col border p-2.5 sm:p-4"
    :class="{
      'rounded-l-xl rounded-r-sm': side === 'left',
      'rounded-l-sm rounded-r-xl': side === 'right',
      'rounded-xl': side === 'single',
    }"
    :aria-label="page.number ? `Page ${page.number}` : 'Blank page'"
    data-testid="binder-page"
  >
    <div class="grid grid-cols-3 gap-1.5 sm:gap-2.5">
      <BinderPocket
        v-for="(entry, index) in page.pockets"
        :key="entry ? entry.card.id : `empty-${index}`"
        :game="game"
        :entry="entry"
      />
    </div>
    <p class="text-muted-foreground mt-2 text-center text-xs tabular-nums sm:mt-3">
      <template v-if="page.number">{{ page.number }}</template>
      <template v-else>&nbsp;</template>
    </p>
  </section>
</template>
