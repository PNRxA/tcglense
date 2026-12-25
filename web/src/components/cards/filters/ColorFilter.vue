<script setup lang="ts">
import { computed, useId } from 'vue'
import { Toggle } from '@/components/ui/toggle'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { COLOR_MODES, COLOR_PIPS, getColors, setColors, type ColorMode } from '@/lib/searchBuilder'

// The colour pips, the colourless toggle and (once a colour is picked) how they compare.
const query = defineModel<string>({ required: true })

const colors = computed(() => getColors(query.value))

function togglePip(letter: string) {
  const { letters, mode } = colors.value
  const next = letters.includes(letter) ? letters.filter((l) => l !== letter) : [...letters, letter]
  query.value = setColors(query.value, { letters: next, colorless: false, mode })
}

function toggleColorless() {
  query.value = setColors(query.value, {
    letters: [],
    colorless: !colors.value.colorless,
    mode: colors.value.mode,
  })
}

function onColorMode(mode: unknown) {
  // A single ToggleGroup emits '' when the active item is re-clicked; keep the mode set.
  if (mode) query.value = setColors(query.value, { ...colors.value, mode: mode as ColorMode })
}

const labelId = useId()

// Shared styling for the round mana pips — a Toggle whose "on" state is a ring, not the
// default filled background (which would clash with the coloured mana glyph).
const pipClass =
  'size-8 max-md:size-11 min-w-0 rounded-full p-0 text-lg opacity-60 hover:bg-transparent hover:opacity-100 data-[state=on]:bg-transparent data-[state=on]:opacity-100 data-[state=on]:ring-2 data-[state=on]:ring-ring data-[state=on]:ring-offset-1 data-[state=on]:ring-offset-background'
</script>

<template>
  <div class="space-y-2">
    <span :id="labelId" class="block text-sm leading-none font-medium">Colors</span>
    <div class="flex flex-wrap items-center gap-1" role="group" :aria-labelledby="labelId">
      <Toggle
        v-for="pip in COLOR_PIPS"
        :key="pip.letter"
        :model-value="colors.letters.includes(pip.letter)"
        :disabled="colors.colorless"
        :aria-label="pip.label"
        :class="pipClass"
        @update:model-value="togglePip(pip.letter)"
      >
        <i :class="['ms', `ms-${pip.letter}`, 'ms-cost']" aria-hidden="true" />
      </Toggle>
      <Toggle
        :model-value="colors.colorless"
        aria-label="Colorless"
        :class="pipClass"
        @update:model-value="toggleColorless"
      >
        <i class="ms ms-c ms-cost" aria-hidden="true" />
      </Toggle>
    </div>
    <ToggleGroup
      v-if="colors.letters.length"
      type="single"
      variant="outline"
      size="sm"
      :model-value="colors.mode"
      aria-label="Colour comparison mode"
      @update:model-value="onColorMode"
    >
      <ToggleGroupItem
        v-for="option in COLOR_MODES"
        :key="option.value"
        :value="option.value"
        class="text-xs"
      >
        {{ option.label }}
      </ToggleGroupItem>
    </ToggleGroup>
  </div>
</template>
