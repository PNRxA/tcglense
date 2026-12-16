<script setup lang="ts">
import { computed } from 'vue'
import type { LifeDeckSeatStats } from '@/lib/api'
import type { WinRecordRow } from '@/lib/lifePlayStats'
import { gamesLabel } from '@/lib/lifePlayStats'
import { winRateLabel } from '@/lib/lifeSeries'
import { WIN_RATE_MIN_GAMES } from '@/lib/lifeLayout'
import PlayStatTile from './PlayStatTile.vue'
import WinRecordTable from './WinRecordTable.vue'

// "Seats playing your decks": the same seats the deck records count, so these totals are the deck
// records added up. A seat is a typed name, so these are your decks' results — a deck you lent a
// friend at your own table counts too, and the caveat says how often that happened.
const props = defineProps<{
  decks: LifeDeckSeatStats
  breakdowns: {
    commander: WinRecordRow[]
    seat: WinRecordRow[]
    pod: WinRecordRow[]
    format: WinRecordRow[]
  }
}>()

const summary = computed(() => props.decks.summary)
const rate = computed(() =>
  summary.value.games >= WIN_RATE_MIN_GAMES ? (winRateLabel(summary.value.win_rate) ?? '—') : '—',
)
</script>

<template>
  <section aria-labelledby="decks-heading" class="space-y-4">
    <div>
      <h2 id="decks-heading" class="text-xl font-semibold tracking-tight">
        Seats playing your decks
      </h2>
      <p class="text-muted-foreground mt-1 text-sm">
        The seats linked to one of your decks in a finished game — the same seats your deck records
        count. They're your decks' results, not strictly yours: a seat is just a name at the table.
      </p>
    </div>

    <div v-if="summary.games === 0" class="bg-card rounded-xl border p-6 text-center">
      <p class="font-medium">None of your decks has a finished game yet</p>
      <p class="text-muted-foreground mx-auto mt-1 max-w-sm text-sm">
        Link a player to one of your decks when you start a game, then record who won.
      </p>
    </div>

    <template v-else>
      <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
        <PlayStatTile
          label="Seats"
          :value="summary.games"
          :hint="`in ${gamesLabel(decks.tables)}`"
        />
        <PlayStatTile label="W–L–D" :value="`${summary.wins}–${summary.losses}–${summary.draws}`" />
        <PlayStatTile
          label="Win rate"
          :value="rate"
          :hint="summary.games < WIN_RATE_MIN_GAMES ? `needs ${WIN_RATE_MIN_GAMES} games` : null"
        />
      </div>

      <p
        v-if="decks.shared_table_games > 0"
        class="bg-info/15 text-info border-info/40 rounded-lg border px-3 py-2 text-sm"
      >
        {{ gamesLabel(decks.shared_table_games) }} had more than one of your decks at the table —
        each seat counts, exactly as in your deck records.
      </p>

      <div class="grid gap-3 lg:grid-cols-2">
        <div class="bg-card rounded-xl border p-4 shadow-sm">
          <h3 class="text-sm font-medium">By commander</h3>
          <p class="text-muted-foreground mb-2 text-xs">
            The commander each deck has now — decks sharing one are merged.
          </p>
          <WinRecordTable
            :rows="breakdowns.commander"
            heading="Commander"
            caption="Your decks' record by commander"
          />
        </div>
        <div class="bg-card rounded-xl border p-4 shadow-sm">
          <h3 class="text-sm font-medium">By seat</h3>
          <p class="text-muted-foreground mb-2 text-xs">Seat order at the table, not turn order.</p>
          <WinRecordTable
            :rows="breakdowns.seat"
            heading="Seat"
            caption="Your decks' record by seat"
          />
        </div>
        <div class="bg-card rounded-xl border p-4 shadow-sm">
          <h3 class="mb-2 text-sm font-medium">By players at the table</h3>
          <WinRecordTable
            :rows="breakdowns.pod"
            heading="Table"
            caption="Your decks' record by players at the table"
          />
        </div>
        <div class="bg-card rounded-xl border p-4 shadow-sm">
          <h3 class="mb-2 text-sm font-medium">By format</h3>
          <WinRecordTable
            :rows="breakdowns.format"
            heading="Format"
            caption="Your decks' record by format"
          />
        </div>
      </div>
    </template>
  </section>
</template>
