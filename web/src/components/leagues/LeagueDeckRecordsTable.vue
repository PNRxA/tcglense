<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import CardModalLink from '@/components/cards/CardModalLink.vue'
import type { LeagueDeckRecord } from '@/lib/api'
import { deckRecordLabel, deckRecordTarget, leagueWinRate, recordText } from '@/lib/leagues'

// Per-player, per-deck records across the league's finished games (the server groups and orders
// them). A deck links to your deck's page, as the life counter's deck records do; a commander
// opens its card in the card-detail modal over the league page (`CardModalLink` — the card page
// stays the href); an unknown deck (one since deleted included) stays plain text. Player and deck
// share a cell so the table fits a phone.
const props = defineProps<{ records: LeagueDeckRecord[]; game: string }>()

// Each record's link target, decided once per row.
const rows = computed(() =>
  props.records.map((record) => ({ record, target: deckRecordTarget(props.game, record) })),
)

function rowKey(record: LeagueDeckRecord): string {
  return `${record.league_player_id}:${record.deck_id ?? ''}:${record.commander_card_id ?? ''}`
}
</script>

<template>
  <div class="overflow-x-auto">
    <table class="w-full text-sm">
      <caption class="sr-only">
        Deck win rates
      </caption>
      <thead class="text-muted-foreground border-b">
        <tr>
          <th scope="col" class="py-2 pr-2 text-left font-medium">Deck · player</th>
          <th scope="col" class="px-2 py-2 text-right font-medium">
            <abbr title="Games played" class="no-underline">GP</abbr>
          </th>
          <th scope="col" class="px-2 py-2 text-right font-medium">
            <abbr title="Wins–losses–draws" class="no-underline">W–L–D</abbr>
          </th>
          <th scope="col" class="py-2 pl-2 text-right font-medium">
            <abbr title="Win rate" class="no-underline">Win %</abbr>
          </th>
        </tr>
      </thead>
      <tbody class="divide-y">
        <tr v-for="{ record, target } in rows" :key="rowKey(record)">
          <th scope="row" class="max-w-[12rem] py-2 pr-2 text-left font-medium sm:max-w-none">
            <RouterLink
              v-if="target?.kind === 'deck'"
              :to="target.to"
              class="block truncate hover:underline"
            >
              {{ deckRecordLabel(record) }}
            </RouterLink>
            <CardModalLink
              v-else-if="target?.kind === 'card'"
              :game="game"
              :id="target.id"
              class="block truncate hover:underline"
            >
              {{ deckRecordLabel(record) }}
            </CardModalLink>
            <span v-else class="text-muted-foreground block truncate italic">
              {{ deckRecordLabel(record) }}
            </span>
            <span class="text-muted-foreground block truncate text-xs font-normal">
              {{ record.player_name }}
            </span>
          </th>
          <td class="px-2 py-2 text-right tabular-nums">{{ record.played }}</td>
          <td class="px-2 py-2 text-right whitespace-nowrap tabular-nums">
            {{ recordText(record) }}
          </td>
          <td class="py-2 pl-2 text-right tabular-nums">
            <span :class="record.win_rate === null ? 'text-muted-foreground' : ''">
              {{ leagueWinRate(record.win_rate) }}
            </span>
          </td>
        </tr>
      </tbody>
    </table>
  </div>
</template>
