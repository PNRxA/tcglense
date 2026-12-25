<script setup lang="ts">
import { computed, ref } from 'vue'
import PreconStatsCardRow from '@/components/precons/stats/PreconStatsCardRow.vue'
import { Button } from '@/components/ui/button'
import type { PreconStaple } from '@/lib/api'
import { sharePct } from '@/lib/preconStats'

// The cards the most precons run: each with how many decks list it and that count as a share of
// the decks the fold could read (`staple_basis`), drawn as a bar. Decks, not copies — the copies
// ride the title text only. Ten rest on the page; "Show all" opens the rest the API sent.
const props = defineProps<{
  game: string
  staples: PreconStaple[]
  basis: number
  minDecks: number
}>()

const COLLAPSED = 10
const expanded = ref(false)
const shown = computed(() => (expanded.value ? props.staples : props.staples.slice(0, COLLAPSED)))
const decksText = (n: number) => `${n.toLocaleString()} ${n === 1 ? 'deck' : 'decks'}`
</script>

<template>
  <section class="bg-card rounded-xl border p-4 shadow-sm" aria-labelledby="precon-staples">
    <h2 id="precon-staples" class="text-base font-semibold">Cards in the most precons</h2>
    <p class="text-muted-foreground mt-0.5 text-xs leading-relaxed">
      Counted over each deck proper (command zone + main deck, never the sideboard), basic lands
      left out; any printing of a card counts once per deck. Only cards in at least
      {{ decksText(minDecks) }} are listed; shares are of the {{ decksText(basis) }} whose lists
      could be read.
    </p>
    <p v-if="!staples.length" class="text-muted-foreground mt-6 mb-2 text-sm">
      No card appears in {{ decksText(minDecks) }} or more yet.
    </p>
    <template v-else>
      <ol class="mt-3 grid grid-cols-1 gap-x-8 md:grid-cols-2">
        <li v-for="staple in shown" :key="staple.card.id">
          <PreconStatsCardRow :game="game" :card="staple.card">
            <div class="mt-1 flex items-center gap-2">
              <div class="bg-muted h-1.5 flex-1 overflow-hidden rounded-full" aria-hidden="true">
                <div class="bg-primary h-full" :style="{ width: sharePct(staple.share) }" />
              </div>
              <span class="text-muted-foreground w-9 text-right text-xs tabular-nums">
                {{ sharePct(staple.share) }}
              </span>
            </div>
            <template #aside>
              <p
                class="text-sm font-semibold tabular-nums"
                :title="`${staple.copies.toLocaleString()} copies across them`"
              >
                {{ decksText(staple.decks) }}
              </p>
            </template>
          </PreconStatsCardRow>
        </li>
      </ol>
      <div v-if="staples.length > COLLAPSED" class="mt-3 flex justify-center">
        <Button variant="ghost" size="sm" :aria-expanded="expanded" @click="expanded = !expanded">
          {{ expanded ? 'Show fewer' : `Show all ${staples.length}` }}
        </Button>
      </div>
    </template>
  </section>
</template>
