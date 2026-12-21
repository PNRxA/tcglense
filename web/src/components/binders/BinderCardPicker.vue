<script setup lang="ts">
import { computed, ref, useTemplateRef, watch } from 'vue'
import { Info, LoaderCircle, Search, TriangleAlert } from '@lucide/vue'
import { Input } from '@/components/ui/input'
import {
  Dialog,
  DialogCloseButton,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import BinderPlacementConsent from '@/components/binders/BinderPlacementConsent.vue'
import CardImage from '@/components/cards/CardImage.vue'
import SegmentedToggle from '@/components/shared/SegmentedToggle.vue'
import { useBinderCardSearch, type BinderPickerSource } from '@/composables/useBinderCardSearch'
import { useBinderGapReserve, type BinderPickerMode } from '@/composables/useBinderGapReserve'
import { useBinderPlacement } from '@/composables/useBinderPlacement'
import { useVisualViewportHeight } from '@/composables/useVisualViewportHeight'
import type { BinderDetail, Card } from '@/lib/api'
import { coverPocketNumber, isCoverPosition, pageOf, placeableFinishes } from '@/lib/binderPages'

// The "add cards" dialog: search, pick a finish, click a card to put it in the target slot.
// It stays open for adding several, stepping to the next free slot after each. A linked
// binder searches your collection first (with what you own), and can switch to every card;
// placing a copy your collection can't cover stops at an explicit "also add it to your
// collection?" step (`useBinderPlacement`). A standalone binder never mentions the collection
// beyond saying it doesn't touch it. Its "Leave a gap" mode reserves the target pocket for the
// clicked card instead (`useBinderGapReserve`): no finish, no collection step — a gap is never
// a copy — and a linked binder searches every card by default (you reserve what you lack).
const props = defineProps<{ game: string; binder: BinderDetail }>()
const open = defineModel<boolean>('open', { default: false })

const gameRef = computed(() => props.game)
const binderRef = computed<BinderDetail | undefined>(() => props.binder)
const placement = useBinderPlacement(gameRef, binderRef)
const gap = useBinderGapReserve(gameRef, binderRef)

const mode = ref<BinderPickerMode>('add')
const MODES = [
  { value: 'add', label: 'Add card' },
  { value: 'gap', label: 'Leave a gap' },
] as const

const source = ref<BinderPickerSource>(props.binder.linked ? 'collection' : 'all')
watch(
  () => props.binder.linked,
  (linked) => (source.value = linked ? 'collection' : 'all'),
)

/** Enter a mode: a linked binder's search follows it (your collection to add, every card to
 * reserve) but stays switchable. A parked consent step is dropped — it belongs to the add it
 * interrupted, and would otherwise block (or later resurface on) the other mode's clicks. */
function setMode(next: BinderPickerMode) {
  mode.value = next
  if (props.binder.linked) source.value = next === 'gap' ? 'all' : 'collection'
  placement.error.value = ''
  gap.error.value = ''
  placement.cancelConfirm()
}
/** The toggle: switch mode keeping the pocket aimed at. An add aimed at the lowest free slot
 * stays position-less (the server's own rule may take the card's gap instead). Locked while a
 * request is in flight — the pocket it would carry over may be the one that request fills. */
const modeModel = computed({
  get: () => mode.value,
  set: (next: BinderPickerMode) => {
    if (next === mode.value || busy.value) return
    const aimed = mode.value === 'gap' ? gap.target.value : placement.target.value
    setMode(next)
    if (next === 'gap') return gap.aim(aimed)
    placement.aim()
    if (aimed != null && aimed !== placement.target.value) placement.aim(aimed)
  },
})

/** Open aimed at `position` (an empty slot — a cover pocket included — or in gap mode a gap to
 * re-reserve), or at the first free page slot — in "Add card" mode unless `mode` says
 * otherwise. Opened with no pocket ("Add cards", "Leave gaps") it never aims at the cover. */
function openAt(position?: number | null, opts: { mode?: BinderPickerMode } = {}) {
  setMode(opts.mode ?? 'add')
  placement.aim(position)
  gap.aim(position)
  placement.notice.value = ''
  gap.notice.value = ''
  open.value = true
}
defineExpose({ openAt })

const SOURCES = [
  { value: 'collection', label: 'In my collection' },
  { value: 'all', label: 'All cards' },
] as const
const finish = ref<'regular' | 'foil'>('regular')
const FINISHES = [
  { value: 'regular', label: 'Regular' },
  { value: 'foil', label: 'Foil' },
] as const

const term = ref('')
const search = useBinderCardSearch(gameRef, source, term, open)

/** The finish a click on this card places: the chosen one where the printing has it. */
function finishFor(card: Card): boolean {
  const avail = placeableFinishes(card)
  if (finish.value === 'foil') return avail.foil || !avail.regular
  return !avail.regular && avail.foil
}

const gapMode = computed(() => mode.value === 'gap')
const target = computed(() => (gapMode.value ? gap.target.value : placement.target.value))
const busy = computed(() => placement.pending.value || gap.pending.value)
const error = computed(() => (gapMode.value ? gap.error.value : placement.error.value))
const notice = computed(() => (gapMode.value ? gap.notice.value : placement.notice.value))

const targetLabel = computed(() => {
  const t = target.value
  if (t == null) return 'This binder is full.'
  const where = isCoverPosition(t)
    ? `the cover, pocket ${coverPocketNumber(t)}`
    : `slot ${t + 1} (page ${pageOf(t, props.binder.rows, props.binder.cols) + 1})`
  const goes = isCoverPosition(t) ? 'goes on' : 'goes in'
  return gapMode.value ? `Next gap ${goes} ${where}.` : `Next card ${goes} ${where}.`
})

// Where focus lands on open — never the first focusable control (the header's X). With a
// mouse, the search box (no `autofocus` attribute: WebKit would honour it and take focus back
// from the panel). On a touch screen, the panel itself: focusing the input would raise the
// on-screen keyboard over half the dialog every time it opens, and a linked binder's cards
// are already listed to tap.
const searchInput = useTemplateRef<{ $el: HTMLInputElement }>('searchInput')
function focusOnOpen(event: Event) {
  const coarse = window.matchMedia?.('(pointer: coarse)').matches ?? false
  const el = coarse ? (event.currentTarget as HTMLElement | null) : searchInput.value?.$el
  if (!el) return
  event.preventDefault()
  el.focus()
}

// The panel fits what is actually on screen: pinned under the top inset, capped to the visible
// height (the visual viewport, so it stays above Chrome's on-screen keyboard — equal to the
// layout viewport on a desktop, where it changes nothing) less that inset and a bottom margin.
const visibleHeight = useVisualViewportHeight()
const panelStyle = computed(() =>
  visibleHeight.value == null ? undefined : { '--picker-visible-h': `${visibleHeight.value}px` },
)

function pickLabel(card: Card): string {
  const name = `${card.name} (${card.set_code.toUpperCase()} #${card.collector_number})`
  return gapMode.value
    ? `Reserve a gap for ${name}`
    : `Add ${finishFor(card) ? 'foil ' : ''}${name}`
}

async function pick(card: Card) {
  if (busy.value || (!gapMode.value && placement.confirm.value) || target.value == null) return
  if (gapMode.value) await gap.reserve(card)
  else await placement.place(card, finishFor(card))
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      anchor="top"
      class="bg-background flex max-h-[calc(min(100dvh,var(--picker-visible-h,100dvh))-max(0.75rem,5svh,var(--safe-top))-max(0.75rem,var(--safe-bottom)))] w-[min(96vw,48rem)] flex-col gap-3 overflow-y-auto overscroll-contain rounded-xl border p-5 shadow-xl"
      :style="panelStyle"
      @open-auto-focus="focusOnOpen"
    >
      <!-- The X lives in the header, outside the scrolling results, so it is always on screen:
           near full-screen on a phone or a folded foldable, the panel leaves almost no overlay
           to tap and there's no Escape key. Normally only the results scroll; on a screen too
           short for the controls plus the results' minimum the whole panel scrolls instead of
           clipping, and the header sticks to its top. -->
      <div class="bg-background sticky -top-5 z-10 -mx-5 -mt-5 flex items-start gap-2 px-5 pt-5">
        <div class="min-w-0 flex-1">
          <DialogTitle class="leading-tight break-words">
            {{ gapMode ? 'Leave gaps in' : 'Add cards to' }} {{ binder.name }}
          </DialogTitle>
          <DialogDescription class="mt-0.5">{{ targetLabel }}</DialogDescription>
        </div>
        <DialogCloseButton class="-mt-2 -mr-2 size-10 shrink-0" icon-class="size-5" />
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <SegmentedToggle v-model="modeModel" :options="MODES" label="Action" :disabled="busy" />
        <SegmentedToggle
          v-if="binder.linked"
          v-model="source"
          :options="SOURCES"
          label="Search in"
        />
        <SegmentedToggle v-if="!gapMode" v-model="finish" :options="FINISHES" label="Finish" />
      </div>

      <div class="relative">
        <Search
          class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"
          aria-hidden="true"
        />
        <Input
          ref="searchInput"
          v-model="term"
          class="pl-8"
          :placeholder="source === 'collection' ? 'Search your collection…' : 'Search every card…'"
          aria-label="Search cards"
        />
      </div>

      <p v-if="gapMode" class="text-muted-foreground flex items-center gap-1.5 text-xs">
        <Info class="size-3.5 shrink-0" aria-hidden="true" />
        A gap holds the pocket for a card you don't have yet — it isn't a copy and doesn't change
        your collection.
      </p>
      <p
        v-else-if="binder.linked && source === 'all'"
        class="bg-warning/15 text-warning flex items-start gap-2 rounded-md px-3 py-2 text-xs"
      >
        <TriangleAlert class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
        This binder is linked to your collection: a card you don't own (or whose copies are all in
        binders already) will ask to be added to your collection too.
      </p>
      <p v-else-if="!binder.linked" class="text-muted-foreground flex items-center gap-1.5 text-xs">
        <Info class="size-3.5 shrink-0" aria-hidden="true" />
        A standalone binder — adding cards here doesn't change your collection.
      </p>

      <!-- The consent step: nothing joins the collection without this yes. -->
      <BinderPlacementConsent
        v-if="!gapMode && placement.confirm.value"
        :pending="placement.confirm.value"
        :busy="placement.pending.value"
        @confirm="placement.confirmAdd()"
        @cancel="placement.cancelConfirm()"
      />

      <p v-if="error" class="text-destructive text-sm" aria-live="polite">
        {{ error }}
      </p>
      <p v-if="notice" class="text-success text-sm" aria-live="polite">
        {{ notice }}
      </p>

      <div class="min-h-40 flex-1 overflow-y-auto pr-1">
        <p
          v-if="search.pending.value"
          class="text-muted-foreground flex items-center gap-2 py-6 text-sm"
        >
          <LoaderCircle class="size-4 animate-spin" aria-hidden="true" /> Searching…
        </p>
        <p v-else-if="search.failed.value" class="text-destructive py-6 text-sm">
          Couldn't search. Please retry.
        </p>
        <p
          v-else-if="source === 'all' && search.debounced.value.length < 2"
          class="text-muted-foreground py-6 text-center text-sm"
        >
          Type a card name to search.
        </p>
        <p
          v-else-if="search.hits.value.length === 0"
          class="text-muted-foreground py-6 text-center text-sm"
        >
          {{
            source === 'collection'
              ? search.debounced.value
                ? 'No cards in your collection match.'
                : 'Your collection is empty — switch to “All cards” to add any card.'
              : 'No cards match.'
          }}
        </p>
        <ul v-else class="grid grid-cols-3 gap-3 sm:grid-cols-4 md:grid-cols-6">
          <li v-for="hit in search.hits.value" :key="hit.card.id">
            <button
              type="button"
              class="group w-full rounded-md text-left outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60"
              :disabled="busy || (!gapMode && !!placement.confirm.value) || target == null"
              :aria-label="pickLabel(hit.card)"
              @click="pick(hit.card)"
            >
              <div class="relative transition group-hover:-translate-y-0.5">
                <CardImage
                  :game="game"
                  :id="hit.card.id"
                  :name="hit.card.name"
                  :has-image="hit.card.has_image"
                  size="small"
                />
                <span
                  v-if="!gapMode && finishFor(hit.card)"
                  class="bg-background/90 text-foil absolute top-1 left-1 rounded px-1 text-[0.6rem] font-semibold uppercase"
                  >Foil</span
                >
              </div>
              <p class="mt-1 truncate text-xs font-medium" :title="hit.card.name">
                {{ hit.card.name }}
              </p>
              <p class="text-muted-foreground truncate text-[0.7rem]">
                {{ hit.card.set_code.toUpperCase() }} #{{ hit.card.collector_number }}
              </p>
              <p v-if="hit.owned" class="text-muted-foreground text-[0.7rem] tabular-nums">
                Own {{ hit.owned.quantity
                }}<template v-if="hit.owned.foil">
                  · <span class="text-foil">{{ hit.owned.foil }} foil</span></template
                >
              </p>
            </button>
          </li>
        </ul>
        <p
          v-if="search.total.value && search.total.value > search.hits.value.length"
          class="text-muted-foreground mt-3 text-xs"
        >
          Showing {{ search.hits.value.length }} of {{ search.total.value.toLocaleString() }} —
          search to narrow it down.
        </p>
      </div>
    </DialogContent>
  </Dialog>
</template>
