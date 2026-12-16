<script setup lang="ts">
import { computed } from 'vue'
import type { LifeCombatStats } from '@/lib/api'
import { COUNTER_META } from '@/lib/lifeCounters'
import type { LossCauseRow } from '@/lib/lifePlayStats'
import { averageLabel } from '@/lib/lifePlayStats'
import PlayCountBars from './PlayCountBars.vue'
import PlayStatTile from './PlayStatTile.vue'

// Commander damage and knockouts for the seats playing your decks — only what the counters
// recorded. Commander damage is the one counter that names who dealt it, so "who knocked you out"
// is honestly "who dealt lethal commander damage"; a loss on life or poison has no source to name,
// and the copy says so rather than guessing.
const props = defineProps<{ combat: LifeCombatStats; lossCauses: LossCauseRow[] }>()

const lethalDamage = COUNTER_META.commander_damage.lethalAt
const lethalPoison = COUNTER_META.poison.lethalAt
const totalLosses = computed(() => props.lossCauses.reduce((n, row) => n + row.count, 0))
const hiddenSources = computed(
  () => props.combat.lethal_sources_total - props.combat.lethal_sources.length,
)
</script>

<template>
  <section aria-labelledby="combat-heading" class="space-y-4">
    <div>
      <h2 id="combat-heading" class="text-xl font-semibold tracking-tight">
        Commander damage &amp; knockouts
      </h2>
      <p class="text-muted-foreground mt-1 text-sm">
        For the seats playing your decks, from the counters you recorded.
      </p>
    </div>

    <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
      <PlayStatTile
        label="Damage dealt / game"
        :value="averageLabel(combat.dealt_per_game)"
        :hint="`${combat.damage_dealt} total`"
      />
      <PlayStatTile
        label="Damage taken / game"
        :value="averageLabel(combat.taken_per_game)"
        :hint="`${combat.damage_taken} total`"
      />
      <PlayStatTile
        label="Games tracking it"
        :value="combat.games"
        hint="with commander damage on"
      />
      <PlayStatTile
        label="Knockouts dealt"
        :value="combat.knockouts"
        :hint="`${lethalDamage}+ from your commander`"
      />
    </div>

    <div class="grid gap-3 lg:grid-cols-2">
      <div class="bg-card rounded-xl border p-4 shadow-sm">
        <h3 class="text-sm font-medium">How your decks went out</h3>
        <p class="text-muted-foreground mb-3 text-xs">
          One cause per lost seat: {{ lethalDamage }} commander damage from one source, then
          {{ lethalPoison }} poison, then life at 0 or below. "Not recorded" is a concession or a
          game that didn't track it.
        </p>
        <PlayCountBars v-if="totalLosses > 0" :rows="lossCauses" label="Losses by cause" />
        <p v-else class="text-muted-foreground text-sm">No losses recorded yet.</p>
      </div>

      <div class="bg-card rounded-xl border p-4 shadow-sm">
        <h3 class="text-sm font-medium">Who dealt lethal commander damage</h3>
        <p class="text-muted-foreground mb-3 text-xs">
          Grouped by the name typed at the table. Life and poison losses don't record who caused
          them, so they aren't counted here.
        </p>
        <ol v-if="combat.lethal_sources.length" class="divide-y text-sm">
          <li
            v-for="(source, index) in combat.lethal_sources"
            :key="`${source.name ?? ''}|${source.playing ?? ''}|${index}`"
            class="flex items-center justify-between gap-3 py-2"
          >
            <span class="min-w-0">
              <span v-if="source.name" class="font-medium">{{ source.name }}</span>
              <span v-else class="text-muted-foreground italic">A player who left the table</span>
              <span v-if="source.playing" class="text-muted-foreground block truncate text-xs">
                playing {{ source.playing }}
              </span>
            </span>
            <span class="shrink-0 font-medium tabular-nums">{{ source.knockouts }}</span>
          </li>
        </ol>
        <p v-else class="text-muted-foreground text-sm">
          No commander has dealt one of your decks lethal damage yet.
        </p>
        <p v-if="hiddenSources > 0" class="text-muted-foreground mt-2 text-xs">
          And {{ hiddenSources }} more.
        </p>
      </div>
    </div>
  </section>
</template>
