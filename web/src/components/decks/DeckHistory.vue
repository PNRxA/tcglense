<script setup lang="ts">
import { ref, toRef, watch } from 'vue'
import { Camera, History, X } from '@lucide/vue'
import { Button, buttonVariants } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from '@/components/ui/sheet'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import DeckSnapshotChanges from '@/components/decks/DeckSnapshotChanges.vue'
import DeckSnapshotRow from '@/components/decks/DeckSnapshotRow.vue'
import { useDeckHistory } from '@/composables/useDeckHistory'
import {
  SNAPSHOT_LABEL_MAX,
  SNAPSHOT_MANUAL_MAX,
  missingCardLine,
  restoreResultMessage,
  snapshotTitle,
} from '@/lib/deckSnapshots'

// The deck page's **History** panel (issue #764): a side sheet, opened from the deck's
// settings menu, listing the deck's snapshots and offering take / changes / restore / delete.
// Snapshots are private, so it lives on the owner's page only (never the public deck view
// or a precon). Nothing is read until the sheet opens; the engine is `useDeckHistory`.
const props = defineProps<{ game: string; deckId: number }>()
const open = defineModel<boolean>('open', { default: false })

const history = useDeckHistory(toRef(props, 'game'), toRef(props, 'deckId'), open)
const {
  listQuery,
  snapshots,
  newLabel,
  takeError,
  taking,
  viewing,
  restoreTarget,
  restoreError,
  restoreResult,
  restoring,
  deleteTarget,
  deleteError,
  deleting,
} = history

// Relative times are measured from the wall clock, read each time the sheet opens and each
// time the list's data updates — not from when the list last loaded, which may be hours ago
// on a reopen (the labels would read stale until the refetch lands). They needn't tick while
// the sheet is open.
const now = ref(Date.now())
watch([open, () => listQuery.dataUpdatedAt.value], () => {
  now.value = Date.now()
})

// The changes view's layout, held here so it survives moving between snapshots (that view
// remounts per snapshot).
const diffLayout = ref<'sections' | 'deck'>('sections')
</script>

<template>
  <Sheet v-model:open="open">
    <SheetContent class="pb-safe-0 w-full gap-0 overflow-y-auto sm:max-w-lg">
      <SheetHeader class="border-b pr-12">
        <SheetTitle class="flex items-center gap-2">
          <History class="size-4" aria-hidden="true" /> History
        </SheetTitle>
        <SheetDescription>
          Snapshots save this deck's cards and sections so you can see what changed or go back.
        </SheetDescription>
      </SheetHeader>

      <div class="space-y-4 p-4">
        <!-- The outcome of the last restore, with its undo. -->
        <div
          v-if="restoreResult"
          class="border-success/30 bg-success/10 rounded-lg border p-3 text-sm"
          role="status"
          data-test="restore-result"
        >
          <div class="flex items-start gap-2">
            <p class="flex-1">{{ restoreResultMessage(restoreResult) }}</p>
            <button
              type="button"
              class="text-muted-foreground hover:text-foreground rounded p-0.5"
              aria-label="Dismiss"
              @click="history.dismissResult"
            >
              <X class="size-4" />
            </button>
          </div>
          <ul v-if="restoreResult.skipped.length" class="text-muted-foreground mt-2 text-xs">
            <!-- One entry per printing (a name can repeat in a section): keyed by index too. -->
            <li
              v-for="(card, index) in restoreResult.skipped"
              :key="`${index}-${card.section}-${card.name}`"
            >
              {{ missingCardLine(card) }}
            </li>
          </ul>
          <Button size="sm" variant="outline" class="mt-2" @click="history.undoRestore"
            >Undo restore</Button
          >
        </div>

        <DeckSnapshotChanges
          v-if="viewing"
          :key="viewing.id"
          v-model:layout="diffLayout"
          :game="game"
          :deck-id="deckId"
          :snapshot="viewing"
          @back="history.backToList"
          @restore="history.requestRestore(viewing)"
        />

        <template v-else>
          <!-- Take a snapshot -->
          <form class="space-y-2" @submit.prevent="history.takeSnapshot">
            <label for="snapshot-label" class="text-sm font-medium">Take a snapshot</label>
            <div class="flex gap-2">
              <Input
                id="snapshot-label"
                v-model="newLabel"
                :maxlength="SNAPSHOT_LABEL_MAX"
                placeholder="Label (optional), e.g. Before the ramp swap"
                class="min-w-0 flex-1"
              />
              <Button type="submit" :disabled="taking">
                <Camera class="size-4" aria-hidden="true" /> {{ taking ? 'Saving…' : 'Take' }}
              </Button>
            </div>
            <p v-if="takeError" class="text-destructive text-sm" aria-live="polite">
              {{ takeError }}
            </p>
            <p v-else class="text-muted-foreground text-xs">
              Up to {{ SNAPSHOT_MANUAL_MAX }} per deck. Automatic ones (taken before a restore or an
              AI assistant's edit) don't count towards that.
            </p>
          </form>

          <LoadingRow v-if="listQuery.isPending.value" label="Loading snapshots…" />
          <p
            v-else-if="listQuery.isLoadingError.value"
            class="text-muted-foreground text-sm"
            aria-live="polite"
          >
            Couldn't load this deck's snapshots.
            <button type="button" class="text-primary underline" @click="listQuery.refetch()">
              Retry
            </button>
          </p>
          <template v-else>
            <StaleNotice
              v-if="listQuery.isRefetchError.value"
              label="Couldn't refresh — showing the snapshots as they last loaded."
            />
            <p v-if="deleteError" class="text-destructive text-sm" aria-live="polite">
              {{ deleteError }}
            </p>
            <div
              v-if="!snapshots.length"
              class="text-muted-foreground rounded-lg border border-dashed p-6 text-center text-sm"
            >
              <p class="text-foreground font-medium">No snapshots yet</p>
              <p class="mt-1">
                Take one before a big change — you can see what changed since, and restore it if the
                change doesn't work out.
              </p>
            </div>
            <ul v-else class="divide-y" aria-label="Snapshots, newest first">
              <DeckSnapshotRow
                v-for="snapshot in snapshots"
                :key="snapshot.id"
                :snapshot="snapshot"
                :now="now"
                :confirming-delete="deleteTarget === snapshot.id"
                :deleting="deleting"
                @changes="history.showChanges(snapshot)"
                @restore="history.requestRestore(snapshot)"
                @delete="history.requestDelete(snapshot.id)"
                @confirm-delete="history.confirmDelete"
                @cancel-delete="history.cancelDelete"
              />
            </ul>
          </template>
        </template>
      </div>

      <!-- Restore confirmation, nested in the sheet so the two modal layers stack: it says
        exactly what is replaced, what is kept, and how to undo. -->
      <Dialog :open="restoreTarget != null" @update:open="history.onRestoreOpenChange">
        <DialogContent class="bg-background w-[min(92vw,26rem)] rounded-xl border p-6 shadow-xl">
          <DialogTitle class="break-words">
            Restore “{{ restoreTarget ? snapshotTitle(restoreTarget) : '' }}”?
          </DialogTitle>
          <DialogDescription>
            This replaces this deck's cards and sections with the snapshot's. Its name, format and
            description are kept. A snapshot of the deck as it is now is saved automatically first,
            so you can undo this.
          </DialogDescription>
          <p v-if="restoreError" class="text-destructive text-sm" aria-live="polite">
            {{ restoreError }}
          </p>
          <div class="mt-2 flex justify-end gap-2">
            <DialogClose :class="buttonVariants({ variant: 'ghost' })" :disabled="restoring">
              Cancel
            </DialogClose>
            <Button :disabled="restoring" @click="history.confirmRestore">
              {{ restoring ? 'Restoring…' : 'Restore' }}
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </SheetContent>
  </Sheet>
</template>
