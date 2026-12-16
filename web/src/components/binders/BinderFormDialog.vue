<script setup lang="ts">
import { computed, reactive, watch } from 'vue'
import { Check, Library, Link2, Minus, Plus } from '@lucide/vue'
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
} from '@/lib/binderPages'

// The "New binder" / "Edit binder" form. One dialog for both: create adds the kind choice
// (linked vs standalone — fixed for good, so it is said so), edit pre-fills from the binder
// and leaves the kind out. The parent owns the mutation and passes back `pending`/`error`.
export interface BinderFormValues {
  name: string
  description: string
  color: string
  rows: number
  cols: number
  linked: boolean
}

const props = defineProps<{
  mode: 'create' | 'edit'
  initial?: Partial<Omit<BinderFormValues, 'description'>> & { description?: string | null }
  pending?: boolean
  error?: string
}>()
const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ submit: [values: BinderFormValues] }>()

const form = reactive<BinderFormValues>({
  name: '',
  description: '',
  color: DEFAULT_BINDER_COLOR,
  rows: BINDER_DEFAULT_DIM,
  cols: BINDER_DEFAULT_DIM,
  linked: true,
})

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
    form.linked = props.initial?.linked ?? true
  },
  { immediate: true },
)

function step(dim: 'rows' | 'cols', delta: number) {
  form[dim] = Math.min(BINDER_MAX_DIM, Math.max(BINDER_MIN_DIM, form[dim] + delta))
}

const valid = computed(
  () =>
    form.name.trim().length > 0 &&
    form.name.trim().length <= BINDER_MAX_NAME &&
    form.description.length <= BINDER_MAX_DESCRIPTION &&
    isBinderColor(form.color),
)

function submit() {
  if (!valid.value || props.pending) return
  emit('submit', {
    ...form,
    name: form.name.trim(),
    description: form.description.trim(),
    color: form.color.toLowerCase(),
  })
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
          <div class="flex flex-wrap items-center gap-5">
            <div class="space-y-2">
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
            </div>
            <!-- A live miniature of one page. -->
            <div
              class="grid w-20 gap-0.5 rounded-sm border p-1"
              :style="{ gridTemplateColumns: `repeat(${form.cols}, minmax(0, 1fr))` }"
              aria-hidden="true"
            >
              <span
                v-for="n in form.rows * form.cols"
                :key="n"
                class="bg-muted aspect-[61/85] rounded-[2px]"
              />
            </div>
            <p class="text-muted-foreground text-xs">{{ form.rows * form.cols }} cards per page</p>
          </div>
        </fieldset>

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

        <p v-if="error" class="text-destructive text-sm" aria-live="polite">{{ error }}</p>

        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
          <Button type="submit" :disabled="!valid || pending">
            {{ mode === 'create' ? 'Create binder' : 'Save' }}
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
