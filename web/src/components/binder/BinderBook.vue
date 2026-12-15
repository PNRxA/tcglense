<script setup lang="ts">
import { computed } from 'vue'
import { ChevronLeft, ChevronRight } from '@lucide/vue'
import BinderPage from '@/components/binder/BinderPage.vue'
import UpdatingOverlay from '@/components/cards/UpdatingOverlay.vue'
import { Button } from '@/components/ui/button'
import { useCardNavList } from '@/composables/useCardNavList'
import type { BinderPage as BinderPageModel } from '@/composables/useBinder'

// The open binder: one page, or a two-page spread with the rings down the spine, between the
// page-turn controls and the "Page X of Y" line. Presentational — every number comes from the
// `useBinder` engine; the turns are emitted. The visible cards are published to the card nav
// registry so the detail modal steps through them (left page, then right) like a grid's.
const props = defineProps<{
  game: string
  pages: BinderPageModel[]
  label: string
  canPrev: boolean
  canNext: boolean
  updating: boolean
}>()
const emit = defineEmits<{ prev: []; next: [] }>()

const spread = computed(() => props.pages.length > 1)

useCardNavList(
  () => props.game,
  () => props.pages.flatMap((p) => p.pockets.flatMap((entry) => (entry ? [entry.card.id] : []))),
)
</script>

<template>
  <div>
    <nav class="mb-3 flex items-center justify-between gap-3" aria-label="Binder pages">
      <Button
        variant="outline"
        size="sm"
        :disabled="!canPrev"
        aria-label="Previous page"
        @click="emit('prev')"
      >
        <ChevronLeft />
        <span class="hidden sm:inline">Previous</span>
      </Button>
      <p class="text-muted-foreground text-sm tabular-nums" aria-live="polite">{{ label }}</p>
      <Button
        variant="outline"
        size="sm"
        :disabled="!canNext"
        aria-label="Next page"
        @click="emit('next')"
      >
        <span class="hidden sm:inline">Next</span>
        <ChevronRight />
      </Button>
    </nav>

    <UpdatingOverlay :loading="updating">
      <!-- The binder's cover: a muted board the page(s) sit on. -->
      <div class="bg-muted shadow-card rounded-2xl border p-2 sm:p-3" data-testid="binder">
        <div v-if="spread" class="grid grid-cols-[1fr_auto_1fr] items-stretch">
          <BinderPage :game="game" :page="pages[0]!" side="left" />
          <!-- The spine: three rings through the gutter. -->
          <div class="flex w-5 flex-col items-center justify-around py-10" aria-hidden="true">
            <span
              v-for="ring in 3"
              :key="ring"
              class="bg-background ring-border h-6 w-3 rounded-full shadow-inner ring-2"
            />
          </div>
          <BinderPage :game="game" :page="pages[1]!" side="right" />
        </div>
        <BinderPage v-else-if="pages[0]" :game="game" :page="pages[0]" side="single" />
      </div>
    </UpdatingOverlay>

    <p class="text-muted-foreground mt-3 hidden text-center text-xs lg:block">
      Tip: use the ← and → keys to turn the page.
    </p>
  </div>
</template>
