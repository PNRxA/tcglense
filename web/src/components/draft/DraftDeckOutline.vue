<script setup lang="ts">
import { computed } from 'vue'
import ManaSymbols from '@/components/cards/ManaSymbols.vue'
import DraftPicksPanel from '@/components/draft/DraftPicksPanel.vue'
import type { DraftCardView, DraftDeckSummary } from '@/lib/api'
import { splitByDeck } from '@/lib/draft'

// A seat's pool as its auto-built 40: the colours, the spell/land split with the basics it
// adds, then the spells it plays and the picks it leaves in the sideboard. The same outline for
// your own pool and for each bot's once the draft is over.
const props = defineProps<{ picks: DraftCardView[]; deck: DraftDeckSummary | null }>()

const split = computed(() => splitByDeck(props.picks, props.deck))
const colorText = computed(() => (props.deck?.colors ?? []).map((c) => `{${c}}`).join(''))
const basicsLine = computed(() =>
  (props.deck?.basics ?? [])
    .filter((basic) => basic.count > 0)
    .map((basic) => `${basic.count} ${basic.name}`)
    .join(', '),
)
</script>

<template>
  <div class="space-y-3">
    <p v-if="deck" class="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
      <ManaSymbols v-if="colorText" :text="colorText" class="text-base" />
      <span v-else class="text-muted-foreground">Colourless</span>
      <span>
        <span class="font-medium tabular-nums">{{ deck.spells }}</span> spells ·
        <span class="font-medium tabular-nums">{{ deck.lands }}</span> lands
      </span>
      <span v-if="basicsLine" class="text-muted-foreground">(adds {{ basicsLine }})</span>
      <span class="text-muted-foreground">· {{ deck.sideboard }} in the sideboard</span>
    </p>
    <p v-else class="text-muted-foreground text-sm">No auto-build for this pool.</p>

    <div class="grid gap-3 md:grid-cols-2">
      <DraftPicksPanel :picks="split.main" title="In the deck" empty="No spells in the deck." />
      <DraftPicksPanel
        :picks="split.sideboard"
        title="Sideboard"
        empty="Every pick made the deck."
      />
    </div>
  </div>
</template>
