<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { usePlayTableContext } from '@/composables/usePlayTable'
import {
  PLAY_DICE_MAX,
  PLAY_DICE_PRESETS,
  PLAY_DIE_SIDES_MAX,
  PLAY_DIE_SIDES_MIN,
  clampRoll,
  diceLabel,
} from '@/lib/playTable'

// A roll the menu's one-click dice don't cover: several dice at once (2d6, 3d6) or an odd die
// (a d3, a d100). The inputs are clamped to the engine's own bounds before anything is sent, so
// the dialog can't ask for a roll the server would refuse. The result is the server's — it lands
// in the log and the announcement banner like every other roll.
const table = usePlayTableContext()

const count = ref<number | string>(1)
const sides = ref<number | string>(6)

const clamped = computed(() => clampRoll(count.value, sides.value))

// Each opening starts from one d6 rather than whatever was rolled last time.
watch(
  () => table.rollOpen.value,
  (open) => {
    if (!open) return
    count.value = 1
    sides.value = 6
  },
)

function rollWith(next: { count: number; sides: number }) {
  table.roll(next.sides, next.count)
  close()
}

function close() {
  table.rollOpen.value = false
}
</script>

<template>
  <Dialog :open="table.rollOpen.value" @update:open="(value: boolean) => !value && close()">
    <DialogContent
      class="bg-background w-[min(92vw,24rem)] rounded-xl border p-5 shadow-xl"
      data-play-dialog="roll"
    >
      <DialogTitle>Custom roll</DialogTitle>
      <DialogDescription>
        The server rolls; everyone at the table sees the result.
      </DialogDescription>

      <div class="mt-3 flex flex-wrap gap-1" role="group" aria-label="Common rolls">
        <Button
          v-for="preset in PLAY_DICE_PRESETS"
          :key="diceLabel(preset.count, preset.sides)"
          variant="outline"
          size="sm"
          :disabled="!table.canAct.value"
          @click="rollWith(preset)"
        >
          {{ diceLabel(preset.count, preset.sides) }}
        </Button>
      </div>

      <!-- `novalidate`: an out-of-range number is clamped (the button says what will be rolled),
        not refused by the browser's own range check. -->
      <form class="mt-4 flex items-end gap-2" novalidate @submit.prevent="rollWith(clamped)">
        <label class="text-sm">
          <span class="text-muted-foreground mb-1 block">Dice</span>
          <Input
            v-model="count"
            type="number"
            min="1"
            :max="PLAY_DICE_MAX"
            class="h-9 w-20"
            aria-label="Number of dice"
          />
        </label>
        <span class="text-muted-foreground pb-2 text-sm" aria-hidden="true">×</span>
        <label class="text-sm">
          <span class="text-muted-foreground mb-1 block">Sides</span>
          <Input
            v-model="sides"
            type="number"
            :min="PLAY_DIE_SIDES_MIN"
            :max="PLAY_DIE_SIDES_MAX"
            class="h-9 w-24"
            aria-label="Sides per die"
          />
        </label>
        <Button type="submit" class="ml-auto" :disabled="!table.canAct.value">
          Roll {{ diceLabel(clamped.count, clamped.sides) }}
        </Button>
      </form>

      <div class="mt-4 flex justify-end">
        <Button variant="outline" @click="close">Cancel</Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
