<script setup lang="ts">
import { computed } from 'vue'
import { GitCompareArrows, RotateCcw, Trash2 } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import type { DeckSnapshotSummary } from '@/lib/api'
import {
  snapshotAbsoluteTime,
  snapshotCardCount,
  snapshotOriginChip,
  snapshotRelativeTime,
  snapshotTitle,
} from '@/lib/deckSnapshots'

// One snapshot in the History panel (issue #764): its name, when, how big, whether the app
// took it (before a restore, or before an AI assistant's edit — issue #774), and the three things to do with it. Delete asks inline ("Delete? Yes / Cancel") —
// lighter than a dialog, since a snapshot is not the deck.
const props = defineProps<{
  snapshot: DeckSnapshotSummary
  /** Epoch ms the relative times are measured from. */
  now: number
  confirmingDelete: boolean
  deleting: boolean
}>()

// "Automatic" for both kinds the app takes (before a restore, before an assistant's edit).
const chip = computed(() => snapshotOriginChip(props.snapshot))

defineEmits<{
  changes: []
  restore: []
  delete: []
  'confirm-delete': []
  'cancel-delete': []
}>()
</script>

<template>
  <li class="py-3" data-test="snapshot-row">
    <div class="flex items-start justify-between gap-3">
      <div class="min-w-0">
        <p class="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm font-medium">
          <span class="min-w-0 break-words">{{ snapshotTitle(snapshot) }}</span>
          <span
            v-if="chip"
            class="bg-info/15 text-info rounded-md px-1.5 py-0.5 text-xs font-medium"
            :title="chip.title"
            data-test="snapshot-origin"
            >{{ chip.label }}</span
          >
        </p>
        <p class="text-muted-foreground mt-0.5 text-xs">
          <time :datetime="snapshot.created_at" :title="snapshotAbsoluteTime(snapshot.created_at)">
            {{ snapshotRelativeTime(snapshot.created_at, now) }}
          </time>
          · <span class="tabular-nums">{{ snapshotCardCount(snapshot) }}</span>
        </p>
      </div>
    </div>

    <div v-if="confirmingDelete" class="mt-2 flex flex-wrap items-center gap-2">
      <span class="text-sm">Delete this snapshot?</span>
      <Button
        size="sm"
        variant="destructive"
        :disabled="deleting"
        @click="$emit('confirm-delete')"
        >{{ deleting ? 'Deleting…' : 'Delete' }}</Button
      >
      <Button size="sm" variant="ghost" :disabled="deleting" @click="$emit('cancel-delete')"
        >Cancel</Button
      >
    </div>
    <div v-else class="mt-2 flex flex-wrap items-center gap-1.5">
      <Button size="sm" variant="outline" @click="$emit('changes')">
        <GitCompareArrows class="size-4" aria-hidden="true" /> Changes
      </Button>
      <Button size="sm" variant="outline" @click="$emit('restore')">
        <RotateCcw class="size-4" aria-hidden="true" /> Restore
      </Button>
      <Button
        size="icon-sm"
        variant="ghost"
        class="text-muted-foreground hover:text-destructive ml-auto"
        :aria-label="`Delete snapshot ${snapshotTitle(snapshot)}`"
        @click="$emit('delete')"
      >
        <Trash2 class="size-4" aria-hidden="true" />
      </Button>
    </div>
  </li>
</template>
