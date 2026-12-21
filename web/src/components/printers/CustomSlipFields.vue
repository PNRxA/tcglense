<script setup lang="ts">
import { computed, nextTick, ref, useId, watch } from 'vue'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import SegmentedToggle from '@/components/shared/SegmentedToggle.vue'
import type { CustomSlipLimits } from '@/lib/api'
import {
  COPY_PREFIX,
  copyOfMax,
  type SlipDraft,
  type SlipDraftIssues,
  type SlipDraftMode,
} from '@/lib/printerSlips'

// The custom token's fields: a quick start (a P/T token or a copy of a card — one wire shape),
// the name (or the copied card's), type line, power / toughness and rules text. Presentational:
// the rules live in `lib/printerSlips.ts`, the engine in `usePrintSlip`.
const props = defineProps<{ limits: CustomSlipLimits; issues: SlipDraftIssues }>()
const draft = defineModel<SlipDraft>('draft', { required: true })
const mode = defineModel<SlipDraftMode>('mode', { required: true })

const MODES = [
  { value: 'pt', label: 'P/T token' },
  { value: 'copy', label: 'Copy of a card' },
] as const

const id = useId()
const nameInput = ref<InstanceType<typeof Input> | null>(null)
const textLength = computed(() => [...draft.value.text].length)

function update<K extends keyof SlipDraft>(key: K, value: SlipDraft[K]) {
  draft.value = { ...draft.value, [key]: value }
}

// A quick start puts the cursor where that kind of token starts.
watch(mode, async () => {
  await nextTick()
  const el = (nameInput.value?.$el ?? null) as HTMLInputElement | null
  el?.focus()
})
</script>

<template>
  <div class="space-y-4">
    <SegmentedToggle v-model="mode" :options="MODES" label="Kind of token" />

    <div class="space-y-1.5">
      <template v-if="mode === 'copy'">
        <Label :for="`${id}-name`">Card it copies</Label>
        <div class="flex items-center gap-2">
          <span class="text-muted-foreground shrink-0 text-sm" aria-hidden="true">
            {{ COPY_PREFIX.trim() }}
          </span>
          <Input
            :id="`${id}-name`"
            ref="nameInput"
            :model-value="draft.copyOf"
            :maxlength="copyOfMax(props.limits)"
            placeholder="Sol Ring"
            autocomplete="off"
            @update:model-value="update('copyOf', String($event))"
          />
        </div>
      </template>
      <template v-else>
        <Label :for="`${id}-name`">Name</Label>
        <Input
          :id="`${id}-name`"
          ref="nameInput"
          :model-value="draft.name"
          :maxlength="limits.name_max"
          placeholder="Beast"
          autocomplete="off"
          @update:model-value="update('name', String($event))"
        />
      </template>
    </div>

    <div class="grid grid-cols-[1fr_auto] items-start gap-3">
      <div class="min-w-0 space-y-1.5">
        <Label :for="`${id}-type`">Type line</Label>
        <Input
          :id="`${id}-type`"
          :model-value="draft.typeLine"
          :maxlength="limits.type_line_max"
          :placeholder="mode === 'copy' ? 'Token Artifact' : 'Token Creature — Beast'"
          autocomplete="off"
          :aria-invalid="issues.typeLine ? true : undefined"
          @update:model-value="update('typeLine', String($event))"
        />
      </div>
      <fieldset class="space-y-1.5">
        <legend class="mb-1.5 text-sm leading-none font-medium select-none">P / T</legend>
        <div class="flex items-center gap-1">
          <Input
            :model-value="draft.power"
            :maxlength="limits.pt_max"
            aria-label="Power"
            placeholder="–"
            autocomplete="off"
            class="w-12 px-2 text-center"
            :aria-invalid="issues.pt ? true : undefined"
            :aria-describedby="issues.pt ? `${id}-pt-issue` : undefined"
            @update:model-value="update('power', String($event))"
          />
          <span class="text-muted-foreground" aria-hidden="true">/</span>
          <Input
            :model-value="draft.toughness"
            :maxlength="limits.pt_max"
            aria-label="Toughness"
            placeholder="–"
            autocomplete="off"
            class="w-12 px-2 text-center"
            :aria-invalid="issues.pt ? true : undefined"
            :aria-describedby="issues.pt ? `${id}-pt-issue` : undefined"
            @update:model-value="update('toughness', String($event))"
          />
        </div>
      </fieldset>
    </div>
    <p v-if="issues.typeLine" class="text-destructive -mt-2 text-xs" role="alert">
      {{ issues.typeLine }}
    </p>
    <p v-if="issues.pt" :id="`${id}-pt-issue`" class="text-destructive -mt-2 text-xs" role="alert">
      {{ issues.pt }}
    </p>

    <div class="space-y-1.5">
      <div class="flex items-baseline justify-between gap-2">
        <Label :for="`${id}-text`">Rules text</Label>
        <span
          class="text-xs tabular-nums"
          :class="textLength > limits.text_max ? 'text-destructive' : 'text-muted-foreground'"
          aria-live="polite"
        >
          {{ textLength }} / {{ limits.text_max }}
        </span>
      </div>
      <Textarea
        :id="`${id}-text`"
        :model-value="draft.text"
        :maxlength="limits.text_max"
        rows="3"
        class="max-h-48"
        :placeholder="
          mode === 'copy'
            ? '{T}: Add {C}{C}.'
            : 'Trample (This creature can deal excess combat damage.)'
        "
        :aria-describedby="`${id}-text-hint`"
        :aria-invalid="issues.text ? true : undefined"
        @update:model-value="update('text', String($event ?? ''))"
      />
      <p :id="`${id}-text-hint`" class="text-muted-foreground text-xs">
        Symbols like {T}, {W} or {2} and (reminder text) print as they do on a card. A new line
        starts a new paragraph.
      </p>
      <p v-if="issues.text" class="text-destructive text-xs" role="alert">{{ issues.text }}</p>
    </div>
  </div>
</template>
