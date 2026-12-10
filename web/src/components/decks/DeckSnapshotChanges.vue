<script setup lang="ts">
import { computed, toRef } from 'vue'
import { ArrowLeft, RotateCcw } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import UpdatingCue from '@/components/cards/UpdatingCue.vue'
import DeckDiffView from '@/components/decks/DeckDiffView.vue'
import { useDeckSnapshotDiffQuery } from '@/composables/useDeckSnapshots'
import type { DeckDiffChange, DeckSnapshotSummary } from '@/lib/api'
import {
  missingCardLine,
  snapshotAbsoluteTime,
  snapshotChangeSummary,
  snapshotTitle,
} from '@/lib/deckSnapshots'

// "What changed since this snapshot" (issue #764), inside the History panel. Mounted only
// while one snapshot is being looked at, so the diff is read only when asked for. The server
// diffs with the **snapshot as base** and the deck now as other, so `added` is in the deck now
// but not in the snapshot — the headings say "since this snapshot" so that can't be misread.
const props = defineProps<{
  game: string
  deckId: number
  snapshot: DeckSnapshotSummary
}>()

defineEmits<{ back: []; restore: [] }>()

// The diff's layout is the History panel's (this view is keyed per snapshot and remounts), so
// moving between snapshots keeps the owner's "By section" / "Whole deck" choice.
const layout = defineModel<'sections' | 'deck'>('layout', { default: 'sections' })

const CHANGE_LABELS: Record<DeckDiffChange, string> = {
  added: 'Added since this snapshot',
  removed: 'Removed since this snapshot',
  changed: 'Count changed since this snapshot',
  finish: 'Finish changed since this snapshot',
}

const snapshotId = computed(() => props.snapshot.id)
const diffQuery = useDeckSnapshotDiffQuery(toRef(props, 'game'), toRef(props, 'deckId'), snapshotId)
const result = computed(() => diffQuery.data.value)
const updating = computed(() => diffQuery.isFetching.value && !diffQuery.isPending.value)
</script>

<template>
  <div class="space-y-4" :aria-busy="updating || undefined">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <Button size="sm" variant="ghost" class="-ml-2" @click="$emit('back')">
        <ArrowLeft class="size-4" aria-hidden="true" /> All snapshots
      </Button>
      <Button size="sm" variant="outline" @click="$emit('restore')">
        <RotateCcw class="size-4" aria-hidden="true" /> Restore this snapshot
      </Button>
    </div>

    <div>
      <h3 class="text-sm font-medium break-words">Changes since “{{ snapshotTitle(snapshot) }}”</h3>
      <p class="text-muted-foreground text-xs" aria-live="polite">
        <template v-if="updating"><UpdatingCue label="Refreshing…" /></template>
        <template v-else-if="result">
          Taken {{ snapshotAbsoluteTime(snapshot.created_at) }} ·
          {{ snapshotChangeSummary(result.diff.summary) }}
        </template>
        <template v-else>Taken {{ snapshotAbsoluteTime(snapshot.created_at) }}</template>
      </p>
    </div>

    <p v-if="diffQuery.isPending.value" class="text-muted-foreground text-sm">
      <UpdatingCue label="Comparing with the deck now…" />
    </p>
    <!-- `isLoadingError`, not `isError` (issue #622): a failed refetch keeps the last answer. -->
    <p v-else-if="diffQuery.isLoadingError.value" class="text-muted-foreground text-sm">
      Couldn't load the changes since this snapshot.
    </p>
    <template v-else-if="result">
      <StaleNotice
        v-if="diffQuery.isRefetchError.value"
        label="Couldn't refresh — showing the changes as they last loaded."
      />
      <DeckDiffView
        v-model:layout="layout"
        :game="game"
        :diff="result.diff"
        :change-labels="CHANGE_LABELS"
        empty-label="No changes since this snapshot."
        moved-only-label="The deck plays the same cards as this snapshot — only which section they're filed under has changed."
      />
      <div v-if="result.missing.length" class="space-y-1" data-test="snapshot-missing">
        <h4 class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          No longer in the catalog
        </h4>
        <p class="text-muted-foreground text-xs">
          This snapshot holds cards that can't be found any more — they can't be compared, and a
          restore skips them.
        </p>
        <ul class="divide-y text-sm">
          <!-- One entry per printing, so a name can repeat within a section: the static,
            server-ordered list is keyed by index too. -->
          <li
            v-for="(card, index) in result.missing"
            :key="`${index}-${card.section}-${card.name}`"
            class="py-1"
          >
            {{ missingCardLine(card) }}
          </li>
        </ul>
      </div>
    </template>
  </div>
</template>
