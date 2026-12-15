<script setup lang="ts">
import { computed } from 'vue'
import { History, Plus, Shuffle } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import LeagueMatchCard from '@/components/leagues/LeagueMatchCard.vue'
import LeaguePairControls from '@/components/leagues/LeaguePairControls.vue'
import type { LeagueDetail, LeagueMatch } from '@/lib/api'
import type { PairRoundBody } from '@/lib/api/leagues'
import { isLeagueFinished } from '@/lib/leagues'

// Rounds and their tables, newest round first (the one being played is the one you came for).
// Every action is emitted — the page's engine (`useLeagueDetail`) runs it.
const props = defineProps<{ detail: LeagueDetail; game: string; busy?: boolean }>()

const emit = defineEmits<{
  pair: [body: PairRoundBody]
  start: [match: LeagueMatch]
  delete: [match: LeagueMatch]
  'add-table': []
  attach: []
}>()

const locked = computed(() => isLeagueFinished(props.detail.league))
const rounds = computed(() => [...props.detail.rounds].reverse())
</script>

<template>
  <div class="space-y-4">
    <LeaguePairControls v-if="!locked" :detail="detail" :busy="busy" @pair="emit('pair', $event)" />

    <div class="flex flex-wrap gap-2">
      <Button variant="outline" size="sm" :disabled="locked || busy" @click="emit('add-table')">
        <Plus class="size-4" /> Add table
      </Button>
      <Button variant="outline" size="sm" :disabled="locked || busy" @click="emit('attach')">
        <History class="size-4" /> Add an existing game
      </Button>
    </div>

    <div v-if="!rounds.length" class="rounded-xl border border-dashed p-6 text-center">
      <Shuffle class="text-muted-foreground mx-auto size-6" aria-hidden="true" />
      <p class="mt-2 font-medium">No rounds yet</p>
      <p class="text-muted-foreground mx-auto mt-1 max-w-sm text-sm">
        <template v-if="locked">This league finished without a round.</template>
        <template v-else>
          Pair the first round and each table gets a game on the life counter — or add a game you've
          already played.
        </template>
      </p>
    </div>

    <section v-for="round in rounds" :key="round.round" :aria-labelledby="`round-${round.round}`">
      <h3 :id="`round-${round.round}`" class="text-muted-foreground mb-2 text-sm font-medium">
        Round {{ round.round }}
      </h3>
      <div class="grid gap-3 sm:grid-cols-2">
        <LeagueMatchCard
          v-for="match in round.matches"
          :key="match.id"
          :match="match"
          :game="game"
          :locked="locked"
          :busy="busy"
          @start="emit('start', match)"
          @delete="emit('delete', match)"
        />
      </div>
    </section>
  </div>
</template>
