<script setup lang="ts">
import { computed } from 'vue'
import ManaSymbols from '@/components/cards/ManaSymbols.vue'
import type { PreconColorIdentityCount } from '@/lib/api'
import { identityGroups, identityHighlights } from '@/lib/preconStats'

// Colour identity spread: all 32 identities, grouped by how many colours they have, each with
// its deck count and a bar against the most-served one — so the over-served identities stand
// out and the empty ones read as gaps ("None yet", dashed), never vanish. Decks whose identity
// couldn't be read are counted apart, never under colourless.
const props = defineProps<{ rows: PreconColorIdentityCount[]; unknown: number }>()

const groups = computed(() => identityGroups(props.rows))
const highlights = computed(() => identityHighlights(props.rows))
const decksText = (n: number) => `${n.toLocaleString()} ${n === 1 ? 'deck' : 'decks'}`
const topLine = computed(() => {
  const { top, topCount } = highlights.value
  if (!top.length) return null
  return `Most served: ${top.join(', ')} (${decksText(topCount)}${top.length > 1 ? ' each' : ''}).`
})
</script>

<template>
  <section class="bg-card rounded-xl border p-4 shadow-sm" aria-labelledby="precon-identities">
    <h2 id="precon-identities" class="text-base font-semibold">Colour identity spread</h2>
    <p class="text-muted-foreground mt-0.5 text-xs leading-relaxed">
      Each deck's identity is its command zone's when it has one, else its main deck's.
      <template v-if="topLine">{{ topLine }}</template>
      {{ highlights.empty }} of {{ highlights.identities }} identities have no precon yet.
    </p>
    <div class="mt-4 space-y-4">
      <div v-for="group in groups" :key="group.size">
        <h3 class="text-muted-foreground mb-1.5 text-xs font-medium tracking-wide uppercase">
          {{ group.label }}
          <span class="tabular-nums normal-case">· {{ decksText(group.total) }}</span>
        </h3>
        <ul class="grid grid-cols-2 gap-2 sm:grid-cols-3 xl:grid-cols-5">
          <li
            v-for="tile in group.tiles"
            :key="tile.key"
            class="rounded-lg border px-2.5 py-2"
            :class="tile.count ? '' : 'border-dashed'"
          >
            <div class="flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5">
              <ManaSymbols
                :text="tile.manaText"
                class="shrink-0 leading-none"
                :class="tile.count ? '' : 'opacity-60'"
                role="img"
                :aria-label="`Colour identity: ${tile.colours}`"
              />
              <span v-if="tile.count" class="text-sm font-semibold tabular-nums">
                {{ tile.count.toLocaleString() }}
              </span>
              <span v-else class="text-muted-foreground text-xs">None yet</span>
            </div>
            <p
              class="mt-1 truncate text-xs"
              :class="tile.count ? '' : 'text-muted-foreground'"
              :title="tile.name"
            >
              {{ tile.name }}
            </p>
            <div class="bg-muted mt-1.5 h-1 overflow-hidden rounded-full" aria-hidden="true">
              <div class="bg-primary h-full" :style="{ width: `${tile.barPct}%` }" />
            </div>
          </li>
        </ul>
      </div>
    </div>
    <p v-if="unknown > 0" class="text-muted-foreground mt-4 text-xs">
      {{ decksText(unknown) }} {{ unknown === 1 ? 'has' : 'have' }} no colour identity to read (none
      of their cards resolved) and {{ unknown === 1 ? "isn't" : "aren't" }} counted above.
    </p>
  </section>
</template>
