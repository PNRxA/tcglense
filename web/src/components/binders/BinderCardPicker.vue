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
import { useBinderPlacement } from '@/composables/useBinderPlacement'
import type { BinderDetail, Card } from '@/lib/api'
import { pageOf, placeableFinishes } from '@/lib/binderPages'

// The "add cards" dialog: search, pick a finish, click a card to put it in the target slot.
// It stays open for adding several, stepping to the next free slot after each. A linked
// binder searches your collection first (with what you own), and can switch to every card;
// placing a copy your collection can't cover stops at an explicit "also add it to your
// collection?" step (`useBinderPlacement`). A standalone binder never mentions the collection
// beyond saying it doesn't touch it.
const props = defineProps<{ game: string; binder: BinderDetail }>()
const open = defineModel<boolean>('open', { default: false })

const gameRef = computed(() => props.game)
const binderRef = computed<BinderDetail | undefined>(() => props.binder)
const placement = useBinderPlacement(gameRef, binderRef)

/** Open aimed at `position` (an empty slot), or at the first free slot. */
function openAt(position?: number | null) {
  placement.aim(position)
  placement.error.value = ''
  placement.notice.value = ''
  placement.cancelConfirm()
  open.value = true
}
defineExpose({ openAt })

const source = ref<BinderPickerSource>(props.binder.linked ? 'collection' : 'all')
watch(
  () => props.binder.linked,
  (linked) => (source.value = linked ? 'collection' : 'all'),
)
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

const targetLabel = computed(() => {
  const t = placement.target.value
  if (t == null) return 'This binder is full.'
  return `Next card goes in slot ${t + 1} (page ${pageOf(t, props.binder.rows, props.binder.cols) + 1}).`
})

// Where focus lands on open — never the first focusable control (the header's X). With a
// mouse, the search box (the focus trap ignores the input's `autofocus`). On a touch screen,
// the panel itself: focusing the input would raise the on-screen keyboard over half the
// dialog every time it opens, and a linked binder's cards are already listed to tap.
const searchInput = useTemplateRef<{ $el: HTMLInputElement }>('searchInput')
function focusOnOpen(event: Event) {
  const coarse = window.matchMedia?.('(pointer: coarse)').matches ?? false
  const target = coarse ? (event.currentTarget as HTMLElement | null) : searchInput.value?.$el
  if (!target) return
  event.preventDefault()
  target.focus()
}

async function pick(card: Card) {
  if (placement.pending.value || placement.confirm.value) return
  await placement.place(card, finishFor(card))
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      class="bg-background flex max-h-[92svh] w-[min(96vw,48rem)] flex-col gap-3 overflow-hidden rounded-xl border p-5 shadow-xl"
      @open-auto-focus="focusOnOpen"
    >
      <!-- The X lives in the header, outside the scrolling results, so it is always on screen:
           near full-screen on a phone or a folded foldable, the panel leaves almost no overlay
           to tap and there's no Escape key. -->
      <div class="flex items-start gap-2">
        <div class="min-w-0 flex-1">
          <DialogTitle class="leading-tight break-words"
            >Add cards to {{ binder.name }}</DialogTitle
          >
          <DialogDescription class="mt-0.5">{{ targetLabel }}</DialogDescription>
        </div>
        <DialogCloseButton class="-mt-2 -mr-2 size-10 shrink-0" icon-class="size-5" />
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <SegmentedToggle
          v-if="binder.linked"
          v-model="source"
          :options="SOURCES"
          label="Search in"
        />
        <SegmentedToggle v-model="finish" :options="FINISHES" label="Finish" />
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
          autofocus
        />
      </div>

      <p
        v-if="binder.linked && source === 'all'"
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
        v-if="placement.confirm.value"
        :pending="placement.confirm.value"
        :busy="placement.pending.value"
        @confirm="placement.confirmAdd()"
        @cancel="placement.cancelConfirm()"
      />

      <p v-if="placement.error.value" class="text-destructive text-sm" aria-live="polite">
        {{ placement.error.value }}
      </p>
      <p v-if="placement.notice.value" class="text-success text-sm" aria-live="polite">
        {{ placement.notice.value }}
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
              :disabled="
                placement.pending.value ||
                !!placement.confirm.value ||
                placement.target.value == null
              "
              :aria-label="`Add ${finishFor(hit.card) ? 'foil ' : ''}${hit.card.name} (${hit.card.set_code.toUpperCase()} #${hit.card.collector_number})`"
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
                  v-if="finishFor(hit.card)"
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
