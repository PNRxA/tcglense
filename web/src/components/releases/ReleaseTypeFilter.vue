<script setup lang="ts">
import { nextTick, ref } from 'vue'
import { Check, X } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Toggle } from '@/components/ui/toggle'
import type { ReleaseTypeOption } from '@/lib/releases'

// The release calendar's type filter: a multi-select row of toggles (the deck colour filter's
// `Toggle` idiom, chip-styled like the art-tag browser's), one per release type. An empty
// selection means every type; the keys, their order and the match live in `lib/releases.ts` —
// this is only the control.
const props = defineProps<{
  options: ReleaseTypeOption[]
  /** Whether the counts are known (the window has loaded) — hidden rather than shown as 0s. */
  counted: boolean
}>()

const model = defineModel<string[]>({ required: true })

function toggle(key: string) {
  model.value = model.value.includes(key)
    ? model.value.filter((selected) => selected !== key)
    : [...model.value, key]
}

// The accessible name starts with exactly what the chip shows (WCAG 2.5.3), then says what the
// number counts: that type's releases across the loaded months, before any filter — so "in
// view" would be false for an unselected type while a filter hides its releases.
function optionName(option: ReleaseTypeOption): string {
  if (!props.counted) return option.label
  const n = option.count
  return `${option.label} ${n} ${n === 1 ? 'release' : 'releases'} in these months`
}

// Clearing hides the Clear button itself, so focus moves to the first toggle rather than
// falling back to the page. A selected toggle is the brand's primary outline + tint, with a
// check — the outline variant's own accent fill is too faint to read as "on".
const groupEl = ref<HTMLElement | null>(null)
async function clear() {
  model.value = []
  await nextTick()
  groupEl.value?.querySelector<HTMLElement>('[data-test="release-type"]')?.focus()
}
</script>

<template>
  <!-- A label column beside the chips; in the navigator's narrow xl column, a line above them. -->
  <div class="flex items-start gap-2 xl:block">
    <!-- The row's label column: "Type", and under it the Clear — there rather than at the end
         of the chips, where it would wrap onto a line of its own and shift the page. -->
    <div
      class="flex w-14 shrink-0 flex-col items-start xl:mb-1.5 xl:h-6 xl:w-auto xl:flex-row xl:items-center xl:justify-between"
    >
      <span
        id="release-type-label"
        class="text-muted-foreground pt-1.5 text-xs font-medium xl:pt-0"
      >
        Type
      </span>
      <Button
        v-if="model.length"
        variant="ghost"
        size="sm"
        class="text-muted-foreground hover:text-foreground -ml-1 h-6 gap-1 px-1 text-xs"
        aria-label="Clear type filter"
        data-test="release-type-clear"
        @click="clear"
      >
        <X class="size-3" />
        Clear
      </Button>
    </div>
    <div
      ref="groupEl"
      role="group"
      aria-labelledby="release-type-label"
      class="flex min-w-0 flex-1 flex-wrap items-center gap-1.5"
    >
      <Toggle
        v-for="option in options"
        :key="option.key"
        variant="outline"
        size="sm"
        :model-value="model.includes(option.key)"
        :aria-label="optionName(option)"
        :data-type="option.key"
        data-test="release-type"
        class="data-[state=on]:border-primary data-[state=on]:bg-primary/10 data-[state=on]:text-foreground h-7 min-w-0 gap-1 px-2 text-xs font-normal shadow-none"
        @update:model-value="toggle(option.key)"
      >
        <Check v-if="model.includes(option.key)" class="text-primary size-3" aria-hidden="true" />
        <span
          :class="
            counted && !option.count && !model.includes(option.key) ? 'text-muted-foreground' : ''
          "
        >
          {{ option.label }}
        </span>
        <span v-if="counted" class="text-muted-foreground tabular-nums">{{ option.count }}</span>
      </Toggle>
    </div>
  </div>
</template>
