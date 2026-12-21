<script setup lang="ts">
import { Info, TriangleAlert } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import type { ScanCommitProblem } from '@/composables/useScanSession'

// Why the tentative card didn't land, and what the user can do about it — the scan page's one
// place for a commit's outcome. A linked binder the collection can't cover asks the explicit
// question ("add it to this binder **and** to your collection?") — only its yes resends with
// `add_to_collection`. A gaps-only miss and a deck card with no automatic section keep the card
// tentative with the reason. A refusal the server explained (a full binder, a gone deck) shows
// that reason and the way out — discard the card or pick another destination — and only a
// transport/server failure reads as a connection problem. What an Undo couldn't reverse is
// listed, never glossed over, and so is a destination that vanished mid-session.
withDefaults(
  defineProps<{
    problem: ScanCommitProblem | null
    undoProblems: string[]
    disabled: boolean
    /** The session fell back to the collection because its destination no longer exists. */
    destinationNotice?: string | null
  }>(),
  { destinationNotice: null },
)

const emit = defineEmits<{ approve: []; decline: [] }>()
</script>

<template>
  <div v-if="problem || undoProblems.length || destinationNotice" class="space-y-2">
    <div
      v-if="destinationNotice"
      class="border-info/40 bg-info/5 flex items-start gap-2 rounded-lg border px-3 py-2 text-sm"
      role="status"
      data-testid="scan-destination-notice"
    >
      <Info class="text-info mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <span>{{ destinationNotice }}</span>
    </div>

    <div
      v-if="problem?.code === 'failed'"
      class="border-destructive/40 text-destructive flex items-start gap-2 rounded-lg border px-3 py-2 text-sm"
      data-testid="scan-commit-failed"
    >
      <TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <span>{{ problem.message }} Check your connection and try again.</span>
    </div>

    <div
      v-else-if="problem?.code === 'refused'"
      role="alert"
      class="border-destructive/40 bg-destructive/5 flex items-start gap-2 rounded-lg border px-3 py-2 text-sm"
      data-testid="scan-commit-refused"
    >
      <TriangleAlert class="text-destructive mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <span>
        {{ problem.message }}
        Discard this card or choose another destination.
      </span>
    </div>

    <div
      v-else-if="problem?.code === 'not_in_collection'"
      role="alert"
      class="border-warning/40 bg-warning/5 space-y-2 rounded-lg border px-3 py-2 text-sm"
    >
      <p class="flex items-start gap-2">
        <TriangleAlert class="text-warning mt-0.5 size-4 shrink-0" aria-hidden="true" />
        <span>
          {{ problem.message }}
          <strong class="font-medium"> Add it to this binder and to your collection? </strong>
        </span>
      </p>
      <div class="flex flex-wrap justify-end gap-2">
        <Button
          variant="ghost"
          size="sm"
          class="min-h-11 lg:min-h-8"
          :disabled="disabled"
          @click="emit('decline')"
        >
          Not now
        </Button>
        <Button size="sm" class="min-h-11 lg:min-h-8" :disabled="disabled" @click="emit('approve')">
          Add to both
        </Button>
      </div>
    </div>

    <div
      v-else-if="problem"
      class="border-warning/40 bg-warning/5 flex items-start gap-2 rounded-lg border px-3 py-2 text-sm"
    >
      <TriangleAlert class="text-warning mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <span>
        {{ problem.message }}
        <template v-if="problem.code === 'no_reserved_gap'">
          Pick another printing, turn off “Only fill reserved gaps”, or discard it.
        </template>
      </span>
    </div>

    <div
      v-if="undoProblems.length"
      class="border-info/40 bg-info/5 flex items-start gap-2 rounded-lg border px-3 py-2 text-sm"
      role="status"
    >
      <Info class="text-info mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <div>
        <p>That undo couldn't reverse everything:</p>
        <ul class="text-muted-foreground list-disc pl-4">
          <li v-for="text in undoProblems" :key="text">{{ text }}</li>
        </ul>
      </div>
    </div>
  </div>
</template>
