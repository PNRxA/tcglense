<script setup lang="ts">
import { Trophy } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import type { LifeLeagueRef } from '@/lib/api'
import { leaguePath } from '@/lib/tools'

// On a life-counter game that is a league match: which table it is, linking back to the league
// (`LifeSessionDetail.league`, filled by the server on every life detail).
defineProps<{ league: LifeLeagueRef; game: string }>()
</script>

<template>
  <RouterLink
    :to="leaguePath(game, league.league_id)"
    class="text-muted-foreground hover:text-foreground inline-flex min-w-0 items-center gap-1.5 text-sm hover:underline"
  >
    <Trophy class="size-4 shrink-0" aria-hidden="true" />
    <span class="truncate">
      Round {{ league.round }} · Table {{ league.table_number }} — {{ league.league_name }}
    </span>
  </RouterLink>
</template>
