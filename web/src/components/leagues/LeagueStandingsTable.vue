<script setup lang="ts">
import type { LeagueStanding } from '@/lib/api'
import { leagueWinRate, recordText } from '@/lib/leagues'

// The standings, as the server ranks them (points → wins → win rate → roster order; level rows
// share a rank). Nothing is computed here but presentation: a win rate with no games is a dash,
// never 0%. Compact enough for a phone at the table — the byes column folds under the name
// below `sm`, so seven columns don't overflow a 390px screen.
defineProps<{ standings: LeagueStanding[] }>()
</script>

<template>
  <div class="overflow-x-auto">
    <table class="w-full text-sm">
      <caption class="sr-only">
        Standings
      </caption>
      <thead class="text-muted-foreground border-b">
        <tr>
          <th scope="col" class="w-8 py-2 pr-2 text-left font-medium">
            <abbr title="Rank" class="no-underline">#</abbr>
          </th>
          <th scope="col" class="py-2 pr-2 text-left font-medium">Player</th>
          <th scope="col" class="px-2 py-2 text-right font-medium">
            <abbr title="Games played" class="no-underline">GP</abbr>
          </th>
          <th scope="col" class="px-2 py-2 text-right font-medium">
            <abbr title="Wins–losses–draws" class="no-underline">W–L–D</abbr>
          </th>
          <th scope="col" class="hidden px-2 py-2 text-right font-medium sm:table-cell">Byes</th>
          <th scope="col" class="px-2 py-2 text-right font-medium">
            <abbr title="Points" class="no-underline">Pts</abbr>
          </th>
          <th scope="col" class="py-2 pl-2 text-right font-medium">
            <abbr title="Win rate" class="no-underline">Win %</abbr>
          </th>
        </tr>
      </thead>
      <tbody class="divide-y">
        <tr
          v-for="row in standings"
          :key="row.league_player_id"
          :class="row.dropped ? 'text-muted-foreground' : ''"
        >
          <td class="py-2 pr-2 tabular-nums">{{ row.rank }}</td>
          <th scope="row" class="max-w-[9rem] py-2 pr-2 text-left font-medium sm:max-w-none">
            <span class="block truncate">{{ row.name }}</span>
            <span v-if="row.dropped" class="text-muted-foreground block text-xs font-normal">
              Dropped
            </span>
            <span
              v-if="row.byes > 0"
              class="text-muted-foreground block text-xs font-normal sm:hidden"
            >
              {{ row.byes }} {{ row.byes === 1 ? 'bye' : 'byes' }}
            </span>
          </th>
          <td class="px-2 py-2 text-right tabular-nums">{{ row.played }}</td>
          <td class="px-2 py-2 text-right whitespace-nowrap tabular-nums">
            {{ recordText(row) }}
          </td>
          <td class="hidden px-2 py-2 text-right tabular-nums sm:table-cell">{{ row.byes }}</td>
          <td class="px-2 py-2 text-right font-semibold tabular-nums">{{ row.points }}</td>
          <td class="py-2 pl-2 text-right tabular-nums">
            <span
              :title="row.win_rate === null ? 'No games played yet' : undefined"
              :class="row.win_rate === null ? 'text-muted-foreground' : ''"
            >
              {{ leagueWinRate(row.win_rate) }}
            </span>
          </td>
        </tr>
      </tbody>
    </table>
  </div>
</template>
