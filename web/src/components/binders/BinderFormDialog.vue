<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { Check, ChevronDown, Library, Link2, Minus, Plus } from '@lucide/vue'
import { Button, buttonVariants } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import BinderCoverField from '@/components/binders/BinderCoverField.vue'
import BinderImportConsent from '@/components/binders/BinderImportConsent.vue'
import BinderImportFields from '@/components/binders/BinderImportFields.vue'
import { useBinderImport } from '@/composables/useBinderImport'
import { ApiError, type ImportBinderRequest } from '@/lib/api'
import {
  BINDER_COLOR_PRESETS,
  DEFAULT_BINDER_COLOR,
  binderInk,
  isBinderColor,
  normalizeBinderColor,
} from '@/lib/binderColor'
import {
  BINDER_DEFAULT_DIM,
  BINDER_MAX_DESCRIPTION,
  BINDER_MAX_DIM,
  BINDER_MAX_NAME,
  BINDER_MIN_DIM,
  MINIATURE_BORDER,
  MINIATURE_BOX,
  MINIATURE_GAP,
  MINIATURE_PADDING,
  pageMiniature,
} from '@/lib/binderPages'

// The "New binder" / "Edit binder" form. One dialog for both: create adds the kind choice
// (linked vs standalone — fixed for good, so it is said so) and an optional "start from a set
// or product" section (the import engine over the new binder's kind and shape, its collection
// yes included); edit pre-fills from the binder and leaves both out. Edit emits `submit` and
// the parent passes back `pending`/`error`; create calls the parent's `create` (which throws on
// a refusal), so the import's consent step can resend it.
export interface BinderFormValues {
  name: string
  description: string
  color: string
  rows: number
  cols: number
  /** Front-cover display pockets, 0–12 (0 = no cover page). */
  cover_slots: number
  linked: boolean
}

const props = defineProps<{
  mode: 'create' | 'edit'
  /** Needed for the create mode's import section (the source pickers). */
  game?: string
  initial?: Partial<Omit<BinderFormValues, 'description'>> & { description?: string | null }
  pending?: boolean
  error?: string
  /** Create mode: make the binder (filled by `request` when given); rejects on a refusal. */
  create?: (values: BinderFormValues, request?: ImportBinderRequest) => Promise<unknown>
}>()
const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ submit: [values: BinderFormValues] }>()

const form = reactive<BinderFormValues>({
  name: '',
  description: '',
  color: DEFAULT_BINDER_COLOR,
  rows: BINDER_DEFAULT_DIM,
  cols: BINDER_DEFAULT_DIM,
  cover_slots: 0,
  linked: true,
})

function step(dim: 'rows' | 'cols', delta: number) {
  form[dim] = Math.min(BINDER_MAX_DIM, Math.max(BINDER_MIN_DIM, form[dim] + delta))
}

// The live page miniature, scaled into a fixed box so the steppers beside it never move.
const miniatureBox = { width: `${MINIATURE_BOX}px`, height: `${MINIATURE_BOX}px` }
const miniature = computed(() => {
  const m = pageMiniature(form.rows, form.cols)
  return {
    width: `${m.width}px`,
    height: `${m.height}px`,
    padding: `${MINIATURE_PADDING}px`,
    gap: `${MINIATURE_GAP}px`,
    borderWidth: `${MINIATURE_BORDER}px`,
    gridTemplateColumns: `repeat(${form.cols}, ${m.cellWidth}px)`,
    gridAutoRows: `${m.cellHeight}px`,
  }
})

const valid = computed(
  () =>
    form.name.trim().length > 0 &&
    form.name.trim().length <= BINDER_MAX_NAME &&
    form.description.length <= BINDER_MAX_DESCRIPTION &&
    isBinderColor(form.color),
)

function values(): BinderFormValues {
  return {
    ...form,
    name: form.name.trim(),
    description: form.description.trim(),
    color: form.color.toLowerCase(),
  }
}

// ----- Create: the optional import -----
const importOn = ref(false)
const createError = ref('')
const creating = ref(false)
const importer = useBinderImport({
  game: computed(() => props.game ?? ''),
  target: computed(() => ({ linked: form.linked, rows: form.rows, cols: form.cols, empty: true })),
  active: computed(() => open.value && importOn.value && props.mode === 'create'),
  send: (request) => props.create!(values(), request),
})
const shownError = computed(
  () => (importOn.value ? importer.error.value : createError.value) || props.error || '',
)
const busy = computed(() => props.pending || creating.value || importer.pending.value)
const importBlocked = computed(
  () =>
    importOn.value &&
    (!importer.spec.value ||
      importer.previewPending.value ||
      importer.summary.value?.tone === 'error' ||
      !!importer.previewError.value ||
      !!importer.confirm.value),
)

// Fresh every time it opens, from the binder being edited (or the defaults).
watch(
  open,
  (isOpen) => {
    if (!isOpen) return
    form.name = props.initial?.name ?? ''
    form.description = props.initial?.description ?? ''
    form.color = normalizeBinderColor(props.initial?.color)
    form.rows = props.initial?.rows ?? BINDER_DEFAULT_DIM
    form.cols = props.initial?.cols ?? BINDER_DEFAULT_DIM
    form.cover_slots = props.initial?.cover_slots ?? 0
    form.linked = props.initial?.linked ?? true
    importOn.value = false
    createError.value = ''
    importer.reset()
  },
  { immediate: true },
)

async function submit() {
  if (!valid.value || busy.value) return
  if (props.mode === 'edit' || !props.create) {
    emit('submit', values())
    return
  }
  if (importOn.value) {
    if (!importBlocked.value) await importer.submit()
    return
  }
  createError.value = ''
  creating.value = true
  try {
    await props.create(values())
  } catch (e) {
    createError.value = e instanceof ApiError ? e.message : 'Could not create the binder.'
  } finally {
    creating.value = false
  }
}

const KINDS = [
  {
    linked: true,
    icon: Link2,
    title: 'Linked to my collection',
    body: "Cards in this binder are copies you own. Adding a card you don't own adds it to your collection too.",
  },
  {
    linked: false,
    icon: Library,
    title: 'Standalone',
    body: 'Not tied to your collection — good for a buy list or a trade binder to share.',
  },
] as const
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      class="bg-background max-h-[92vh] w-[min(94vw,32rem)] overflow-y-auto rounded-xl border p-6 shadow-xl"
    >
      <DialogTitle>{{ mode === 'create' ? 'New binder' : 'Edit binder' }}</DialogTitle>
      <DialogDescription>
        {{
          mode === 'create'
            ? 'Name it, pick a cover and a page layout.'
            : 'Changing the layout reflows the pages — no card changes slot.'
        }}
      </DialogDescription>

      <form class="mt-3 space-y-5" @submit.prevent="submit">
        <div class="space-y-1.5">
          <Label for="binder-name">Name</Label>
          <Input
            id="binder-name"
            v-model="form.name"
            :maxlength="BINDER_MAX_NAME"
            placeholder="Trade binder"
            autofocus
          />
        </div>
        <div class="space-y-1.5">
          <Label for="binder-description"
            >Description <span class="text-muted-foreground font-normal">(optional)</span></Label
          >
          <Textarea
            id="binder-description"
            v-model="form.description"
            :maxlength="BINDER_MAX_DESCRIPTION"
            rows="2"
          />
        </div>

        <fieldset class="space-y-2">
          <legend class="text-sm font-medium">Cover colour</legend>
          <div class="flex flex-wrap items-center gap-2">
            <button
              v-for="preset in BINDER_COLOR_PRESETS"
              :key="preset.value"
              type="button"
              class="flex size-8 items-center justify-center rounded-full border shadow-sm outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2"
              :style="{ backgroundColor: preset.value, color: binderInk(preset.value) }"
              :aria-label="preset.label"
              :aria-pressed="form.color === preset.value"
              @click="form.color = preset.value"
            >
              <Check v-if="form.color === preset.value" class="size-4" aria-hidden="true" />
            </button>
            <label
              class="text-muted-foreground hover:text-foreground flex items-center gap-1.5 text-xs"
            >
              <!-- The native picker, clipped to a swatch-shaped circle. -->
              <span
                class="relative size-8 overflow-hidden rounded-full border shadow-sm focus-within:ring-2 focus-within:ring-ring focus-within:ring-offset-2"
              >
                <input
                  v-model="form.color"
                  type="color"
                  class="absolute -inset-2 size-12 cursor-pointer border-0 p-0"
                  aria-label="Custom colour"
                />
              </span>
              Custom
            </label>
          </div>
        </fieldset>

        <fieldset class="space-y-2">
          <legend class="text-sm font-medium">Page layout</legend>
          <!-- Fixed footprint whatever the shape: the miniature sits in a fixed square, and the
               count has its own line, so nothing here moves as the steppers are clicked. -->
          <div class="flex flex-wrap items-center gap-4">
            <div class="w-44 shrink-0 space-y-2">
              <div
                v-for="dim in ['rows', 'cols'] as const"
                :key="dim"
                class="flex items-center gap-2 text-sm"
              >
                <span class="text-muted-foreground w-16">{{
                  dim === 'rows' ? 'Rows' : 'Columns'
                }}</span>
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  class="size-8"
                  :aria-label="`Fewer ${dim === 'rows' ? 'rows' : 'columns'}`"
                  :disabled="form[dim] <= BINDER_MIN_DIM"
                  @click="step(dim, -1)"
                >
                  <Minus class="size-3.5" />
                </Button>
                <span class="w-5 text-center font-medium tabular-nums" aria-live="polite">{{
                  form[dim]
                }}</span>
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  class="size-8"
                  :aria-label="`More ${dim === 'rows' ? 'rows' : 'columns'}`"
                  :disabled="form[dim] >= BINDER_MAX_DIM"
                  @click="step(dim, 1)"
                >
                  <Plus class="size-3.5" />
                </Button>
              </div>
              <p class="text-muted-foreground text-xs tabular-nums">
                {{ form.rows * form.cols }} cards per page
              </p>
            </div>
            <!-- A live miniature of one page, fitted into the box. -->
            <div
              class="flex shrink-0 items-center justify-center"
              :style="miniatureBox"
              aria-hidden="true"
            >
              <div class="grid rounded-sm border" :style="miniature">
                <span v-for="n in form.rows * form.cols" :key="n" class="bg-muted rounded-[2px]" />
              </div>
            </div>
          </div>
        </fieldset>

        <BinderCoverField v-model="form.cover_slots" :color="form.color" />

        <fieldset v-if="mode === 'create'" class="space-y-2">
          <legend class="text-sm font-medium">Kind</legend>
          <div class="grid gap-2 sm:grid-cols-2" role="radiogroup" aria-label="Binder kind">
            <button
              v-for="kind in KINDS"
              :key="String(kind.linked)"
              type="button"
              role="radio"
              :aria-checked="form.linked === kind.linked"
              class="rounded-lg border p-3 text-left transition outline-none focus-visible:ring-2 focus-visible:ring-ring"
              :class="
                form.linked === kind.linked
                  ? 'border-primary bg-primary/5 ring-primary/40 ring-1'
                  : 'hover:border-primary/50'
              "
              @click="form.linked = kind.linked"
            >
              <span class="flex items-center gap-1.5 text-sm font-medium">
                <component :is="kind.icon" class="size-4" aria-hidden="true" />
                {{ kind.title }}
              </span>
              <span class="text-muted-foreground mt-1 block text-xs">{{ kind.body }}</span>
            </button>
          </div>
          <p class="text-muted-foreground text-xs">The kind can't be changed later.</p>
        </fieldset>

        <section v-if="mode === 'create' && game" class="rounded-lg border">
          <button
            type="button"
            class="flex w-full items-center justify-between gap-2 px-3 py-2.5 text-left text-sm font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring rounded-lg"
            :aria-expanded="importOn"
            aria-controls="binder-create-import"
            @click="importOn = !importOn"
          >
            <span>
              Start from a set or product
              <span class="text-muted-foreground font-normal">(optional)</span>
            </span>
            <ChevronDown
              class="size-4 transition-transform"
              :class="importOn ? 'rotate-180' : ''"
              aria-hidden="true"
            />
          </button>
          <div v-if="importOn" id="binder-create-import" class="border-t p-3">
            <BinderImportFields
              v-model:form="importer.form.value"
              :game="game"
              :linked="form.linked"
              :gaps="importer.gaps.value"
              :summary="importer.summary.value"
              :preview-pending="importer.previewPending.value"
              :preview-error="importer.previewError.value"
            />
          </div>
        </section>

        <BinderImportConsent
          v-if="importOn && importer.confirm.value"
          :count="importer.confirm.value.count"
          :pending="importer.pending.value || importer.previewPending.value"
          @confirm="importer.confirmAdd()"
          @cancel="importer.cancelConfirm()"
        />

        <p v-if="shownError" class="text-destructive text-sm" aria-live="polite">
          {{ shownError }}
        </p>

        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
          <Button type="submit" :disabled="!valid || busy || importBlocked">
            {{
              mode === 'edit'
                ? 'Save'
                : importOn
                  ? busy
                    ? 'Creating…'
                    : 'Create and import'
                  : 'Create binder'
            }}
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
