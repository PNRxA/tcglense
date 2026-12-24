<script setup lang="ts">
import { computed, ref } from 'vue'
import { RouterLink, useRoute, useRouter } from 'vue-router'
import {
  ArrowLeft,
  Eraser,
  Import,
  LayoutGrid,
  Pencil,
  Plus,
  SquareDashed,
  Trash2,
} from '@lucide/vue'
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import BinderArrangeBar from '@/components/binders/BinderArrangeBar.vue'
import BinderArrangeConfirm from '@/components/binders/BinderArrangeConfirm.vue'
import BinderCardPicker from '@/components/binders/BinderCardPicker.vue'
import BinderFillGaps from '@/components/binders/BinderFillGaps.vue'
import BinderFormDialog from '@/components/binders/BinderFormDialog.vue'
import BinderGapActions from '@/components/binders/BinderGapActions.vue'
import BinderImportDialog from '@/components/binders/BinderImportDialog.vue'
import BinderMoveBanner from '@/components/binders/BinderMoveBanner.vue'
import BinderPlacementConsent from '@/components/binders/BinderPlacementConsent.vue'
import BinderShareButton from '@/components/binders/BinderShareButton.vue'
import BinderSpread from '@/components/binders/BinderSpread.vue'
import BinderSummaryLine from '@/components/binders/BinderSummaryLine.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import ScanCardsLink from '@/components/collection/ScanCardsLink.vue'
import { useBinderQuery } from '@/composables/binderQueries'
import { useBinderArrange } from '@/composables/useBinderArrange'
import { useBinderEditor } from '@/composables/useBinderEditor'
import { useBinderGapActions } from '@/composables/useBinderGapActions'
import type { BinderPickerMode } from '@/composables/useBinderGapReserve'
import { useBinderReservations } from '@/composables/useBinderReservations'
import { useLatestMessage } from '@/composables/useLatestMessage'
import type { ImportBinderResponse } from '@/lib/api'
import { moveLanding } from '@/lib/binderArrange'
import { pageOf, pageQueryValue } from '@/lib/binderPages'
import { usePageMeta } from '@/lib/seo'

// The owner's binder: header (facts, import, share, edit, delete) over the open binder. Adding
// goes through the picker (an empty pocket — a cover pocket included — aims it at that slot,
// "Add cards" at the first free page slot, never the cover); so does leaving a gap by hand (its
// "Leave a gap" mode — "Leave gaps" aims at the first free page slot, a clicked pocket or a
// gap's "Reserve for another card" at that pocket, the cover's included); moving, removing,
// editing and deleting are `useBinderEditor`'s; gaps (an import's or reserved by hand, the
// cover's included: fill one, fill every one the collection can — `BinderFillGaps` — and
// clear) are `useBinderReservations`'; buying them, adding them to the wish list and scanning
// into the binder are `useBinderGapActions`' (`BinderGapActions`); a finished import turns to the
// page it starts on. The one status line under the toolbar is whichever of those flows spoke
// last (`useLatestMessage`).
const props = defineProps<{ game: string; id: string }>()
const game = computed(() => props.game)
const binderId = computed(() => Number(props.id))

const query = useBinderQuery(game, binderId)
const binder = computed(() => query.data.value)
usePageMeta({ title: computed(() => binder.value?.name ?? 'Binder'), noindex: true })

const editor = useBinderEditor(game, binder)
const arrange = useBinderArrange(game, binder, { onStart: editor.cancelMove })
const picker = ref<InstanceType<typeof BinderCardPicker> | null>(null)
const pickerOpen = ref(false)
function openPicker(position?: number, mode: BinderPickerMode = 'add') {
  editor.cancelMove()
  arrange.leave()
  picker.value?.openAt(position ?? null, { mode })
}
function pickUp(position: number, drag = false) {
  arrange.leave()
  if (drag) editor.startDrag(position)
  else editor.pickUp(position)
}

// What a click on each pocket lands while a target is picked: the rearranging target first,
// else the card picked up (swap or insert, by the remembered mode).
const filled = computed(() => new Set(binder.value?.slots.map((s) => s.position)))
function landingAt(position: number) {
  if (arrange.target.value) return arrange.landingAt(position)
  const from = editor.moving.value
  if (from == null) return null
  return moveLanding(from, position, filled.value.has(position), editor.moveMode.value)
}
function land(position: number) {
  if (arrange.target.value) void arrange.land(position)
  else void editor.drop(position)
}
const spread = ref<InstanceType<typeof BinderSpread> | null>(null)

const gaps = useBinderReservations(game, binder)
const gapActions = useBinderGapActions(game, binderId, binder)
const status = useLatestMessage([
  { error: () => gapActions.error.value, busy: () => gapActions.pending.value },
  { error: () => editor.slotError.value, busy: () => editor.slotBusy.value },
  {
    error: () => arrange.error.value,
    notice: () => arrange.notice.value,
    busy: () => arrange.busy.value,
  },
  { error: () => gaps.error.value, notice: () => gaps.notice.value, busy: () => gaps.busy.value },
])
const importOpen = ref(false)
const route = useRoute()
const router = useRouter()
function onImported({ plan, binder: b }: ImportBinderResponse) {
  const gapsLeft = plan.reserved > 0 ? `, ${plan.reserved} gaps left` : ''
  status.say(`Imported ${plan.placed} cards from ${plan.source_name}${gapsLeft}.`)
  // An import never lands on the cover, so this is a page (an explicit `?page=1` when the
  // binder opens on its cover).
  const page = pageQueryValue(pageOf(plan.start_position, b.rows, b.cols), b.cover_slots)
  void router.replace({ query: { ...route.query, page } })
}
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <RouterLink
      :to="`/binders/${game}`"
      class="text-muted-foreground hover:text-foreground mb-3 inline-flex items-center gap-1.5 text-sm md:hidden"
    >
      <ArrowLeft class="size-4" /> All binders
    </RouterLink>

    <LoadingRow v-if="query.isPending.value" label="Loading binder…" />
    <div v-else-if="query.isError.value" class="py-16 text-center">
      <h1 class="text-xl font-semibold">Binder not found</h1>
      <p class="text-muted-foreground mt-2">It may have been deleted.</p>
    </div>

    <template v-else-if="binder">
      <!-- The facts get a full-width row of their own, so the line never squeezes. Below lg they
           sit between the title and the buttons; from lg they go last, so the buttons share the
           title's row whenever they fit (else they take their own row above the facts, with 16px
           under it — the `lg:mb-2` — as before). -->
      <header class="mb-4 flex flex-wrap items-start justify-between gap-x-4 gap-y-2">
        <div class="min-w-0 flex-1 basis-64 space-y-1">
          <h1 class="text-2xl font-semibold tracking-tight break-words">{{ binder.name }}</h1>
          <p
            v-if="binder.description"
            class="text-muted-foreground max-w-prose text-sm whitespace-pre-line"
          >
            {{ binder.description }}
          </p>
        </div>
        <BinderSummaryLine :binder="binder" class="basis-full lg:order-last" />
        <div class="mt-2 flex flex-wrap gap-2 lg:mt-0 lg:mb-2">
          <Button size="sm" @click="openPicker()"><Plus class="size-4" /> Add cards</Button>
          <Button variant="outline" size="sm" @click="openPicker(undefined, 'gap')">
            <SquareDashed class="size-4" /> Leave gaps
          </Button>
          <Button
            :variant="arrange.active.value ? 'default' : 'outline'"
            size="sm"
            :aria-pressed="arrange.active.value"
            @click="arrange.toggleMode"
          >
            <LayoutGrid class="size-4" /> Rearrange
          </Button>
          <Button variant="outline" size="sm" @click="importOpen = true">
            <Import class="size-4" /> Import set or product
          </Button>
          <ScanCardsLink :destination="gapActions.scanInto.value">Scan cards</ScanCardsLink>
          <BinderShareButton :game="game" :binder="binder" />
          <Button
            variant="outline"
            size="sm"
            aria-label="Edit binder"
            title="Edit binder"
            @click="editor.openEdit"
          >
            <Pencil class="size-4" />
          </Button>
          <Button
            variant="outline"
            size="sm"
            aria-label="Delete binder"
            title="Delete binder"
            @click="editor.deleteOpen.value = true"
          >
            <Trash2 class="size-4" />
          </Button>
        </div>
      </header>

      <!-- What to do about the gaps: one row once there is room for both halves. -->
      <div class="min-[88rem]:flex min-[88rem]:items-center min-[88rem]:gap-6">
        <BinderGapActions
          v-model:open="gapActions.wishlistOpen.value"
          :game="game"
          :linked="binder.linked"
          :reserved="gapActions.reserved.value"
          :fillable="gapActions.fillable.value"
          :buy-source="gapActions.buySource.value"
          :buy-note="gapActions.buyNote.value"
          :buy-empty="gapActions.buyEmpty.value"
          :pending="gapActions.pending.value"
          :result="gapActions.result.value"
          @add-to-wishlist="gapActions.addToWishlist"
        >
          <Button variant="outline" size="sm" @click="gaps.clearAllOpen.value = true">
            <Eraser class="size-4" /> Clear gaps
          </Button>
        </BinderGapActions>
        <BinderFillGaps
          v-model:open="gaps.fillAllOpen.value"
          :binder="binder"
          :busy="gaps.busy.value"
          @confirm="gaps.fillAll"
        />
      </div>

      <BinderMoveBanner
        v-if="editor.moving.value != null"
        v-model:mode="editor.moveMode.value"
        kind="move"
        @cancel="editor.cancelMove"
      />
      <BinderMoveBanner
        v-else-if="arrange.target.value?.kind === 'shift'"
        kind="shift"
        @cancel="arrange.cancelTarget"
      />
      <BinderArrangeBar
        v-if="arrange.active.value"
        :summary="arrange.summary.value"
        :picking="!!arrange.target.value"
        :busy="arrange.busy.value"
        :empty-count="arrange.emptyCount.value"
        @select-page="arrange.selectPage(spread?.visiblePositions ?? [])"
        @move="arrange.startBlockMove"
        @remove="arrange.requestRemove(false)"
        @remove-close-up="arrange.requestRemove(true)"
        @clear="arrange.clearSelection"
        @compact="arrange.requestCompact"
        @cancel-pick="arrange.cancelTarget"
        @done="arrange.leave"
      />
      <p
        v-if="status.message.value"
        :class="status.message.value.tone === 'error' ? 'text-destructive' : 'text-success'"
        class="mb-3 text-sm"
        aria-live="polite"
      >
        {{ status.message.value.text }}
      </p>

      <BinderSpread
        ref="spread"
        :game="game"
        :binder="binder"
        :moving="editor.moving.value"
        :landing="landingAt"
        :busy="editor.slotBusy.value || arrange.busy.value"
        :selecting="arrange.active.value"
        :selected="arrange.selected.value"
        :picking="!!arrange.target.value"
        :reach="arrange.reach.value"
        @add="openPicker"
        @remove="editor.removeAt"
        @pick-up="pickUp"
        @drag-start="pickUp($event, true)"
        @drag-end="editor.endDrag"
        @drop="land"
        @fill="gaps.fill"
        @clear="gaps.clear"
        @reserve="openPicker($event, 'gap')"
        @shift-from="arrange.startShift"
        @insert-pocket="arrange.insertPocketAt"
        @close-up="arrange.closeUpAt"
        @toggle="arrange.toggle"
      />
      <BinderArrangeConfirm
        :confirm="arrange.confirm.value"
        :summary="arrange.summary.value"
        :empty-count="arrange.emptyCount.value"
        :linked="binder.linked"
        :busy="arrange.busy.value"
        @confirm="arrange.confirmPending"
        @cancel="arrange.cancelConfirm"
      />

      <BinderCardPicker ref="picker" v-model:open="pickerOpen" :game="game" :binder="binder" />
      <BinderImportDialog
        v-model:open="importOpen"
        :game="game"
        :binder="binder"
        @imported="onImported"
      />
      <!-- "Place this card" on a gap the collection can't cover: the same explicit yes. -->
      <Dialog
        :open="!!gaps.placement.confirm.value"
        @update:open="(o: boolean) => !o && gaps.placement.cancelConfirm()"
      >
        <DialogContent class="bg-background w-[min(92vw,28rem)] rounded-xl border p-5 shadow-xl">
          <DialogTitle>Add to your collection?</DialogTitle>
          <BinderPlacementConsent
            v-if="gaps.placement.confirm.value"
            class="mt-3"
            :pending="gaps.placement.confirm.value"
            :busy="gaps.placement.pending.value"
            @confirm="gaps.placement.confirmAdd()"
            @cancel="gaps.placement.cancelConfirm()"
          />
        </DialogContent>
      </Dialog>
      <Dialog v-model:open="gaps.clearAllOpen.value">
        <DialogContent class="bg-background w-[min(92vw,24rem)] rounded-xl border p-6 shadow-xl">
          <DialogTitle>Clear every gap?</DialogTitle>
          <DialogDescription class="text-muted-foreground mt-1 text-sm">
            The {{ binder.reserved.length }} reserved pockets become plain empty ones. No card
            moves.
          </DialogDescription>
          <div class="mt-5 flex justify-end gap-2">
            <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
            <Button :disabled="gaps.busy.value" @click="gaps.clear()">Clear gaps</Button>
          </div>
        </DialogContent>
      </Dialog>
      <BinderFormDialog
        v-model:open="editor.editOpen.value"
        mode="edit"
        :initial="binder"
        :pending="editor.editPending.value"
        :error="editor.editError.value"
        @submit="editor.submitEdit"
      />
      <Dialog v-model:open="editor.deleteOpen.value">
        <DialogContent class="bg-background w-[min(92vw,24rem)] rounded-xl border p-6 shadow-xl">
          <DialogTitle>Delete {{ binder.name }}?</DialogTitle>
          <DialogDescription class="text-muted-foreground mt-1 text-sm">
            This removes the binder and empties its pages.
            {{ binder.linked ? 'Your collection keeps every card.' : '' }} This can't be undone.
          </DialogDescription>
          <p v-if="editor.deleteError.value" class="text-destructive mt-3 text-sm">
            {{ editor.deleteError.value }}
          </p>
          <div class="mt-5 flex justify-end gap-2">
            <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
            <Button
              variant="destructive"
              :disabled="editor.deletePending.value"
              @click="editor.confirmDelete"
            >
              Delete binder
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </template>
  </div>
</template>
