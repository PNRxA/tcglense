<script setup lang="ts" generic="T extends string">
// A small pressed-button segmented control: one choice of a few, every option visible. The
// deck "cards needed" page's two toggles (card/printing, every deck/I move cards) and the
// shared-cards page's scope picker share it, so they look and announce alike. A picker with
// more options than fit on a phone line belongs in `RadioSelectMenu` instead.
defineProps<{
  options: readonly { value: T; label: string }[]
  /** Names the group for assistive tech ("Matching mode"). */
  label: string
  /** Locks every option (e.g. while the choice would race an in-flight request). */
  disabled?: boolean
}>()
const model = defineModel<T>({ required: true })
</script>

<template>
  <div class="inline-flex rounded-lg border p-0.5" role="group" :aria-label="label">
    <button
      v-for="option in options"
      :key="option.value"
      type="button"
      class="rounded-md px-3 py-1 text-sm transition disabled:opacity-60"
      :class="
        model === option.value
          ? 'bg-primary text-primary-foreground'
          : 'text-muted-foreground hover:text-foreground'
      "
      :aria-pressed="model === option.value"
      :disabled="disabled"
      @click="model = option.value"
    >
      {{ option.label }}
    </button>
  </div>
</template>
