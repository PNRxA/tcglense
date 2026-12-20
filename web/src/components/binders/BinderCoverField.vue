<script setup lang="ts">
import { computed } from 'vue'
import { Minus, Plus } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { binderCoverStyle } from '@/lib/binderColor'
import { BINDER_MAX_COVER_SLOTS, MINIATURE_BOX, coverColumns } from '@/lib/binderPages'

// The binder form's "Front cover" field: a stepper for the cover's display pockets (0 = no
// cover page, up to `BINDER_MAX_COVER_SLOTS`) beside a miniature of the cover in the chosen
// colour, its pockets laid out as the cover draws them (`coverColumns`). Fixed footprint, like
// the page layout's miniature, so nothing moves as it steps.
const slots = defineModel<number>({ required: true })
const props = defineProps<{ color: string }>()

function step(delta: number) {
  slots.value = Math.min(BINDER_MAX_COVER_SLOTS, Math.max(0, slots.value + delta))
}

const box = { width: `${MINIATURE_BOX}px`, height: `${MINIATURE_BOX}px` }
const cover = computed(() => binderCoverStyle(props.color))
const grid = computed(() => ({
  gridTemplateColumns: `repeat(${coverColumns(slots.value)}, 0.6rem)`,
}))
</script>

<template>
  <fieldset class="space-y-2">
    <legend class="text-sm font-medium">Front cover</legend>
    <div class="flex flex-wrap items-center gap-4">
      <div class="w-44 shrink-0 space-y-2">
        <div class="flex items-center gap-2 text-sm">
          <span class="text-muted-foreground w-16">Pockets</span>
          <Button
            type="button"
            variant="outline"
            size="icon"
            class="size-8"
            aria-label="Fewer cover pockets"
            :disabled="slots <= 0"
            @click="step(-1)"
          >
            <Minus class="size-3.5" />
          </Button>
          <span
            class="w-5 text-center font-medium tabular-nums"
            aria-live="polite"
            data-testid="cover-slots-value"
            >{{ slots }}</span
          >
          <Button
            type="button"
            variant="outline"
            size="icon"
            class="size-8"
            aria-label="More cover pockets"
            :disabled="slots >= BINDER_MAX_COVER_SLOTS"
            @click="step(1)"
          >
            <Plus class="size-3.5" />
          </Button>
        </div>
        <p class="text-muted-foreground text-xs">
          Display pockets on the front cover — 0 for no cover page.
        </p>
      </div>
      <!-- The cover in miniature: spine, colour and its window of pockets. -->
      <div class="flex shrink-0 items-center justify-center" :style="box" aria-hidden="true">
        <div
          class="flex h-20 w-16 overflow-hidden rounded-l-sm rounded-r-md shadow-sm"
          :style="cover"
        >
          <span class="w-1.5 shrink-0" style="background-color: var(--binder-spine)" />
          <div class="flex flex-1 items-center justify-center">
            <div v-if="slots > 0" class="bg-card grid gap-px rounded-[2px] p-0.5" :style="grid">
              <span
                v-for="n in slots"
                :key="n"
                class="bg-muted aspect-[61/85] rounded-[1px] border border-dashed"
              />
            </div>
            <span v-else class="text-[0.55rem] font-medium opacity-70">No cover</span>
          </div>
        </div>
      </div>
    </div>
  </fieldset>
</template>
