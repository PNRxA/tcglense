<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { ChevronRight, Layers, Trash2 } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { Button } from '@/components/ui/button'
import type { DraftSessionSummary } from '@/lib/api'
import { draftSessionPath } from '@/lib/tools'
import { deckPath } from '@/lib/universalSearch'

// One of the caller's drafts on the hub: what it was, where it got to, and the way back in.
const props = defineProps<{ game: string; draft: DraftSessionSummary; deleting?: boolean }>()
const emit = defineEmits<{ delete: [id: number] }>()

const complete = computed(() => props.draft.status === 'complete')
const chip = computed(() =>
  complete.value
    ? { label: 'Complete', classes: 'bg-success/15 text-success' }
    : { label: 'Drafting', classes: 'bg-info/15 text-info' },
)
// The same "Pack R of N · pick P" as the session's own header (`pick_in_round`, the pick within
// the pack — never the draft-wide `pick_number`).
const progress = computed(() =>
  complete.value
    ? `${props.draft.players} players · ${props.draft.packs_per_player} ` +
      `${props.draft.packs_per_player === 1 ? 'pack' : 'packs'} each`
    : `Pack ${props.draft.round} of ${props.draft.packs_per_player} · ` +
      `pick ${props.draft.pick_in_round} · ${props.draft.players} players`,
)
const started = computed(() => new Date(props.draft.created_at).toLocaleDateString())

// The delete confirmation swaps the trash button out, so focus is moved by hand: into the
// confirmation (its Cancel) on the way in, back to the trash button on Cancel.
const confirming = ref(false)
const row = ref<HTMLElement | null>(null)
const promptId = computed(() => `draft-delete-${props.draft.id}`)

async function focusIn(selector: string) {
  await nextTick()
  row.value?.querySelector<HTMLElement>(selector)?.focus()
}

function askToDelete() {
  confirming.value = true
  void focusIn('[data-delete-cancel]')
}

function cancelDelete() {
  confirming.value = false
  void focusIn('[data-delete-ask]')
}
</script>

<template>
  <div ref="row" class="bg-card flex flex-wrap items-center gap-3 rounded-xl border p-4">
    <div class="min-w-0 flex-1">
      <p class="flex flex-wrap items-center gap-2 font-medium">
        <span class="truncate">{{ draft.product_name }}</span>
        <span class="shrink-0 rounded-full px-2 py-0.5 text-xs font-medium" :class="chip.classes">
          {{ chip.label }}
        </span>
      </p>
      <p class="text-muted-foreground mt-1 truncate text-sm">
        {{ progress }} · started {{ started }}
      </p>
    </div>

    <template v-if="confirming">
      <p :id="promptId" class="text-sm" role="status">
        Delete this draft? A deck saved from it stays.
      </p>
      <Button
        variant="destructive"
        size="sm"
        :disabled="deleting"
        :aria-describedby="promptId"
        @click="emit('delete', draft.id)"
      >
        Delete
      </Button>
      <Button
        variant="outline"
        size="sm"
        data-delete-cancel
        :aria-describedby="promptId"
        @click="cancelDelete"
      >
        Cancel
      </Button>
    </template>
    <template v-else>
      <Button v-if="draft.deck_id !== null" as-child variant="ghost" size="sm">
        <RouterLink :to="deckPath(game, draft.deck_id)">
          <Layers class="size-4" aria-hidden="true" /> Deck
        </RouterLink>
      </Button>
      <Button as-child variant="outline" size="sm">
        <RouterLink :to="draftSessionPath(game, draft.id)">
          {{ complete ? 'Open' : 'Resume' }} <ChevronRight class="size-4" aria-hidden="true" />
        </RouterLink>
      </Button>
      <Button
        variant="ghost"
        size="icon-sm"
        :aria-label="`Delete the ${draft.product_name} draft`"
        data-delete-ask
        @click="askToDelete"
      >
        <Trash2 class="size-4" aria-hidden="true" />
      </Button>
    </template>
  </div>
</template>
