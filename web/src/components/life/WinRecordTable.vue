<script setup lang="ts">
import type { WinRecordRow } from '@/lib/lifePlayStats'
import { winRateLabel } from '@/lib/lifeSeries'
import { WIN_RATE_MIN_GAMES } from '@/lib/lifeLayout'

// One "your decks" breakdown (by commander, seat, pod size or format): games, W–L–D and a win
// rate. Same sample-size honesty as the deck records table — below `WIN_RATE_MIN_GAMES` the tally
// is shown in full but the rate says why it isn't quoted. W–L–D share one column, and Games
// (their sum) is dropped below `sm`, so the table still fits a phone. `caption` is the table's
// accessible name (visually hidden — the card's own heading already says it on screen).
defineProps<{ rows: WinRecordRow[]; heading: string; caption: string }>()
</script>

<template>
  <div class="overflow-x-auto">
    <table class="w-full text-sm">
      <caption class="sr-only">
        {{
          caption
        }}
      </caption>
      <thead class="text-muted-foreground border-b">
        <tr>
          <th scope="col" class="py-2 pr-3 text-left font-medium">{{ heading }}</th>
          <th scope="col" class="hidden px-2 py-2 text-right font-medium sm:table-cell">Games</th>
          <th scope="col" class="px-2 py-2 text-right font-medium whitespace-nowrap">
            <abbr title="Wins – losses – draws" class="no-underline">W–L–D</abbr>
          </th>
          <th scope="col" class="py-2 pl-2 text-right font-medium">Win rate</th>
        </tr>
      </thead>
      <tbody class="divide-y">
        <tr v-for="row in rows" :key="row.key">
          <td class="py-2 pr-3">
            <span class="font-medium">{{ row.label }}</span>
            <span v-if="row.detail" class="text-muted-foreground block text-xs">{{
              row.detail
            }}</span>
          </td>
          <td class="hidden px-2 py-2 text-right tabular-nums sm:table-cell">
            {{ row.record.games }}
          </td>
          <td class="px-2 py-2 text-right whitespace-nowrap tabular-nums">
            {{ row.record.wins }}–{{ row.record.losses }}–{{ row.record.draws }}
          </td>
          <td class="py-2 pl-2 text-right whitespace-nowrap">
            <span
              v-if="row.record.games >= WIN_RATE_MIN_GAMES"
              class="font-medium tabular-nums"
              data-testid="win-rate"
            >
              {{ winRateLabel(row.record.win_rate) }}
            </span>
            <span
              v-else
              class="text-muted-foreground text-xs"
              :title="`A win rate needs at least ${WIN_RATE_MIN_GAMES} games to mean anything.`"
            >
              too few games
            </span>
          </td>
        </tr>
      </tbody>
    </table>
  </div>
</template>
