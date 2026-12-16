<script setup lang="ts">
import { computed, useId } from 'vue'
import { LoaderCircle, TriangleAlert } from '@lucide/vue'
import BinderImportSourcePicker from '@/components/binders/BinderImportSourcePicker.vue'
import SegmentedToggle from '@/components/shared/SegmentedToggle.vue'
import type { BinderImportForm, PlanSummary } from '@/lib/binderImport'

// The set/product import's fields, shared by the import dialog and the new-binder form: the
// source, the order, (linked) what to fill, the gaps option, (a binder already in use) where to
// start, and the dry run's one-line plan. The engine (`useBinderImport`) owns the state; this is
// markup over its form (v-model) and its answers.
const props = defineProps<{
  game: string
  linked: boolean
  /** The binder already holds cards or gaps, so where to start is a choice. */
  showStart?: boolean
  /** Whether the gaps option applies (linked, filling from what you own). */
  gaps: boolean
  summary: PlanSummary | null
  previewPending?: boolean
  previewError?: string
}>()
const form = defineModel<BinderImportForm>('form', { required: true })

const ORDERS = [
  { value: 'number', label: 'Collector number' },
  { value: 'name', label: 'Name' },
  { value: 'type', label: 'Type' },
] as const
const STARTS = [
  { value: 'next_page', label: 'Start on a new page' },
  { value: 'next_slot', label: 'Right after the last card' },
] as const

function field<K extends keyof BinderImportForm>(key: K) {
  return computed({
    get: () => form.value[key],
    set: (value: BinderImportForm[K]) => (form.value = { ...form.value, [key]: value }),
  })
}
const order = field('order')
const fill = field('fill')
const start = field('start')
const leaveGaps = field('leaveGaps')

const whole = computed(() =>
  form.value.kind === 'product' ? 'Every guaranteed card' : 'The whole set',
)
const FILLS = computed(() => [
  {
    value: 'owned' as const,
    title: 'Cards I own',
    body: 'Only copies your collection has free (not already in a linked binder).',
  },
  {
    value: 'all' as const,
    title: whole.value,
    body: 'Cards your collection lacks are added to it too — you’ll be asked first.',
  },
])
const gapsReason = computed(() =>
  props.gaps
    ? 'Keeps every card at its place in the order, with an empty pocket showing what goes there.'
    : props.linked
      ? 'Every card gets a pocket, so there are no gaps to leave.'
      : 'A standalone binder takes every card, so there are no gaps to leave.',
)
const gapsId = useId()
// Shown unticked while it doesn't apply (the form keeps the choice for when it does again).
function onGaps(event: Event) {
  leaveGaps.value = (event.target as HTMLInputElement).checked
}
</script>

<template>
  <div class="space-y-4">
    <BinderImportSourcePicker v-model:form="form" :game="game" />

    <div class="space-y-1.5">
      <p class="text-sm font-medium">Order</p>
      <SegmentedToggle v-model="order" :options="ORDERS" label="Order" />
    </div>

    <fieldset v-if="linked" class="space-y-1.5">
      <legend class="text-sm font-medium">Fill with</legend>
      <div class="grid gap-2 sm:grid-cols-2" role="radiogroup" aria-label="Fill with">
        <button
          v-for="option in FILLS"
          :key="option.value"
          type="button"
          role="radio"
          :aria-checked="fill === option.value"
          class="rounded-lg border p-3 text-left transition outline-none focus-visible:ring-2 focus-visible:ring-ring"
          :class="
            fill === option.value
              ? 'border-primary bg-primary/5 ring-primary/40 ring-1'
              : 'hover:border-primary/50'
          "
          @click="fill = option.value"
        >
          <span class="block text-sm font-medium">{{ option.title }}</span>
          <span class="text-muted-foreground mt-1 block text-xs">{{ option.body }}</span>
        </button>
      </div>
    </fieldset>

    <div class="flex items-start gap-2">
      <input
        :id="gapsId"
        :checked="gaps && leaveGaps"
        @change="onGaps"
        type="checkbox"
        class="accent-primary mt-0.5 size-4 rounded border"
        :disabled="!gaps"
        :aria-describedby="`${gapsId}-hint`"
      />
      <label :for="gapsId" class="text-sm" :class="gaps ? '' : 'text-muted-foreground'">
        <span class="font-medium">Leave gaps for cards I don’t have yet</span>
        <span :id="`${gapsId}-hint`" class="text-muted-foreground block text-xs">
          {{ gapsReason }}
        </span>
      </label>
    </div>

    <div v-if="showStart" class="space-y-1.5">
      <p class="text-sm font-medium">Where to start</p>
      <SegmentedToggle v-model="start" :options="STARTS" label="Where to start" />
    </div>

    <div aria-live="polite" class="min-h-5 text-sm">
      <p v-if="previewError" class="text-destructive flex items-start gap-1.5">
        <TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" /> {{ previewError }}
      </p>
      <p
        v-else-if="previewPending && !summary"
        class="text-muted-foreground flex items-center gap-1.5"
      >
        <LoaderCircle class="size-4 animate-spin" aria-hidden="true" /> Planning…
      </p>
      <template v-else-if="summary">
        <p
          class="tabular-nums"
          :class="[
            summary.tone === 'ok' ? 'text-muted-foreground' : '',
            summary.tone === 'warn' ? 'text-warning' : '',
            summary.tone === 'error' ? 'text-muted-foreground' : '',
            previewPending ? 'opacity-60' : '',
          ]"
          data-testid="binder-import-plan"
        >
          {{ summary.parts.join(' · ') }}
        </p>
        <p v-if="summary.problem" class="text-destructive mt-1 flex items-start gap-1.5">
          <TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          {{ summary.problem }}
        </p>
      </template>
    </div>
  </div>
</template>
