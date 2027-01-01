<script setup lang="ts">
import { computed, nextTick, ref, useId, watch } from 'vue'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import SlipArtPicker from '@/components/printers/SlipArtPicker.vue'
import SegmentedToggle from '@/components/shared/SegmentedToggle.vue'
import type { CustomSlipLimits } from '@/lib/api'
import {
  COPY_PREFIX,
  charCount,
  cleanText,
  copyOfMax,
  type SlipDraft,
  type SlipDraftIssues,
  type SlipDraftMode,
} from '@/lib/printerSlips'

// The custom token's fields: a quick start (a P/T token or a copy of a card — one wire shape),
// the name (or the copied card's), type line, power / toughness, rules text and optional art.
// Presentational:
// the rules live in `lib/printerSlips.ts`, the engine in `usePrintSlip`. `disabled` locks every
// field (the quick start included) while a print is being sent, so the token can't change
// under a job already on its way.
const props = defineProps<{
  limits: CustomSlipLimits
  issues: SlipDraftIssues
  disabled?: boolean
}>()
const draft = defineModel<SlipDraft>('draft', { required: true })
const mode = defineModel<SlipDraftMode>('mode', { required: true })

const MODES = [
  { value: 'pt', label: 'P/T token' },
  { value: 'copy', label: 'Copy of a card' },
] as const

const id = useId()
const nameInput = ref<InstanceType<typeof Input> | null>(null)
// The counter counts what prints (the cleaned text, in characters) — what the server bounds.
const textLength = computed(() => charCount(cleanText(draft.value.text)))
const textOver = computed(() => textLength.value > props.limits.text_max)
// A missing name is only an error once something was typed there and cleared again.
const nameTouched = ref(false)
const nameError = computed(() => (nameTouched.value ? (props.issues.name ?? null) : null))

function update<K extends keyof SlipDraft>(key: K, value: SlipDraft[K]) {
  draft.value = { ...draft.value, [key]: value }
}

function updateName(key: 'name' | 'copyOf', value: string) {
  if (value) nameTouched.value = true
  update(key, value)
}

function focusName() {
  const el = (nameInput.value?.$el ?? null) as HTMLInputElement | null
  el?.focus()
}

// A quick start puts the cursor where that kind of token starts.
watch(mode, async () => {
  nameTouched.value = false
  await nextTick()
  focusName()
})

defineExpose({ focusName })
</script>

<template>
  <!-- A native fieldset: disabling it disables every control inside, the toggle's buttons too.
       No margin class on it: the form's `space-y-*` spaces it from the printer row by its
       bottom margin. -->
  <fieldset class="min-w-0 space-y-4" :disabled="disabled">
    <legend class="sr-only">Token</legend>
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
            :aria-invalid="nameError ? true : undefined"
            :aria-describedby="`${id}-name-hint`"
            @update:model-value="updateName('copyOf', String($event))"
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
          :aria-invalid="nameError ? true : undefined"
          :aria-describedby="`${id}-name-hint`"
          @update:model-value="updateName('name', String($event))"
        />
      </template>
      <p
        :id="`${id}-name-hint`"
        class="text-xs"
        :class="nameError ? 'text-destructive' : 'text-muted-foreground'"
        :role="nameError ? 'alert' : undefined"
      >
        <template v-if="nameError">{{ nameError }}</template>
        <template v-else-if="mode === 'copy'">
          Required. Prints as “{{ COPY_PREFIX }}…” across the top.
        </template>
        <template v-else>Required. Prints across the top of the slip.</template>
      </p>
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
          :id="`${id}-text-count`"
          class="text-xs tabular-nums"
          :class="textOver ? 'text-destructive font-medium' : 'text-muted-foreground'"
        >
          {{ textLength }} / {{ limits.text_max }}<span class="sr-only"> characters</span>
        </span>
      </div>
      <!-- No hard cap at the server's limit: it bounds the *cleaned* text in characters, which
           the browser's UTF-16 maxlength can't measure; twice the limit only guards a paste. -->
      <Textarea
        :id="`${id}-text`"
        :model-value="draft.text"
        :maxlength="limits.text_max * 2"
        rows="3"
        class="max-h-48"
        :placeholder="
          mode === 'copy'
            ? '{T}: Add {C}{C}.'
            : 'Trample (This creature can deal excess combat damage.)'
        "
        :aria-describedby="
          [`${id}-text-count`, `${id}-text-hint`, issues.text ? `${id}-text-issue` : '']
            .filter(Boolean)
            .join(' ')
        "
        :aria-invalid="issues.text ? true : undefined"
        @update:model-value="update('text', String($event ?? ''))"
      />
      <p :id="`${id}-text-hint`" class="text-muted-foreground text-xs">
        Symbols like {T}, {W} or {2} and (reminder text) print as they do on a card. A new line
        starts a new paragraph.
      </p>
      <p v-if="issues.text" :id="`${id}-text-issue`" class="text-destructive text-xs" role="alert">
        {{ issues.text }}
      </p>
    </div>

    <SlipArtPicker
      :model-value="draft.art"
      :suggestion="mode === 'copy' ? draft.copyOf : draft.name"
      @update:model-value="update('art', $event)"
    />
  </fieldset>
</template>
