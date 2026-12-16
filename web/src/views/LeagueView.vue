<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import { Button } from '@/components/ui/button'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import LeagueAttachDialog from '@/components/leagues/LeagueAttachDialog.vue'
import LeagueConfirmDialog from '@/components/leagues/LeagueConfirmDialog.vue'
import LeagueDeckRecordsTable from '@/components/leagues/LeagueDeckRecordsTable.vue'
import LeagueHeader from '@/components/leagues/LeagueHeader.vue'
import LeaguePlayerDialog from '@/components/leagues/LeaguePlayerDialog.vue'
import LeagueRosterPanel from '@/components/leagues/LeagueRosterPanel.vue'
import LeagueRoundsPanel from '@/components/leagues/LeagueRoundsPanel.vue'
import LeagueSettingsDialog from '@/components/leagues/LeagueSettingsDialog.vue'
import LeagueStandingsTable from '@/components/leagues/LeagueStandingsTable.vue'
import LeagueTableDialog from '@/components/leagues/LeagueTableDialog.vue'
import { useGameName } from '@/composables/useCatalog'
import { useLeagueDetail } from '@/composables/useLeagueDetail'
import { leaguePath, leaguesPath, toolsPath } from '@/lib/tools'
import { usePageMeta } from '@/lib/seo'

// One league: standings first (why you opened it), then the rounds (what to play next), the
// roster, and how each deck has done. The engine is `useLeagueDetail`; the sections are
// presentational components under `components/leagues/`.
const props = defineProps<{ game: string; leagueId: string }>()
const game = toRef(props, 'game')
const leagueId = computed(() => Number(props.leagueId))

const gameName = useGameName(game)
const engine = useLeagueDetail(game, leagueId)
const {
  query,
  detail,
  league,
  locked,
  busy,
  actionError,
  dialogError,
  removeRefusedFor,
  editingPlayer,
  matchToDelete,
  settingsOpen,
  tableOpen,
  attachOpen,
  playerOpen,
  deleteMatchOpen,
  deleteLeagueOpen,
} = engine

const name = computed(() => league.value?.name ?? 'League')

const crumbs = computed(() => [
  { label: 'Tools', to: '/tools' },
  { label: gameName.value, to: toolsPath(game.value) },
  { label: 'Leagues', to: leaguesPath(game.value) },
  { label: name.value },
])

usePageMeta({
  title: () => `${name.value} — ${gameName.value} leagues`,
  canonicalPath: () => leaguePath(game.value, leagueId.value),
  noindex: true,
})

const matchLabel = computed(() => {
  const match = matchToDelete.value
  if (!match) return ''
  return match.state === 'bye'
    ? `the bye in round ${match.round}`
    : `table ${match.table_number} of round ${match.round}`
})
</script>

<template>
  <div class="mx-auto max-w-5xl px-4 py-8">
    <PageBreadcrumbs :items="crumbs" />

    <LoadingRow v-if="query.isPending.value" label="Loading league…" />

    <div v-else-if="query.isError.value && !detail" class="py-12">
      <p class="text-destructive">
        {{
          query.error.value?.status === 404
            ? "That league doesn't exist."
            : "Couldn't load the league. Please retry."
        }}
      </p>
      <Button class="mt-4" variant="outline" as-child>
        <RouterLink :to="leaguesPath(game)">Back to leagues</RouterLink>
      </Button>
    </div>

    <template v-else-if="detail && league">
      <LeagueHeader
        :league="league"
        :busy="busy"
        @settings="engine.openDialog('settings')"
        @finish="engine.finishLeague"
        @reopen="engine.reopenLeague"
        @delete="engine.openDialog('delete-league')"
      />

      <p
        v-if="locked"
        class="bg-muted text-muted-foreground mb-4 rounded-lg px-3 py-2 text-sm"
        role="status"
      >
        This league is finished, so its roster and tables are frozen. Reopen it to make changes.
      </p>
      <p
        v-if="actionError"
        class="border-destructive/40 bg-destructive/10 text-destructive mb-4 rounded-lg border px-3 py-2 text-sm"
        role="alert"
      >
        {{ actionError }}
      </p>

      <div class="grid gap-8 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <div class="min-w-0 space-y-8">
          <section aria-labelledby="league-standings">
            <h2 id="league-standings" class="mb-3 text-lg font-semibold">Standings</h2>
            <div v-if="detail.standings.length" class="bg-card rounded-xl border p-3 sm:p-4">
              <LeagueStandingsTable :standings="detail.standings" />
            </div>
            <p v-else class="text-muted-foreground text-sm">
              Add players and the standings appear here.
            </p>
          </section>

          <section aria-labelledby="league-rounds">
            <h2 id="league-rounds" class="mb-3 text-lg font-semibold">Rounds</h2>
            <LeagueRoundsPanel
              :detail="detail"
              :game="game"
              :busy="busy"
              @pair="engine.pairRound"
              @start="engine.startMatch"
              @delete="engine.askDeleteMatch"
              @add-table="engine.openDialog('table')"
              @attach="engine.openDialog('attach')"
            />
          </section>
        </div>

        <div class="min-w-0 space-y-8">
          <section aria-labelledby="league-players">
            <h2 id="league-players" class="mb-3 text-lg font-semibold">Players</h2>
            <LeagueRosterPanel
              :detail="detail"
              :busy="busy"
              :remove-refused-for="removeRefusedFor"
              @add="engine.addPlayerDialog"
              @edit="engine.editPlayerDialog"
              @drop="engine.setDropped"
              @remove="engine.removeMember"
            />
          </section>

          <section aria-labelledby="league-decks">
            <h2 id="league-decks" class="mb-3 text-lg font-semibold">Deck win rates</h2>
            <div v-if="detail.decks.length" class="bg-card rounded-xl border p-3 sm:p-4">
              <LeagueDeckRecordsTable :records="detail.decks" :game="game" />
            </div>
            <p v-else class="text-muted-foreground text-sm">
              Finish a league game and each player's deck record shows here. Set a player's default
              deck so their games count towards it.
            </p>
          </section>
        </div>
      </div>

      <LeagueSettingsDialog
        v-model:open="settingsOpen"
        :league="league"
        :game="game"
        :busy="busy"
        :error="dialogError"
        @save="engine.saveSettings"
      />
      <LeagueTableDialog
        v-model:open="tableOpen"
        :detail="detail"
        :busy="busy"
        :error="dialogError"
        @create="engine.addTable"
      />
      <LeagueAttachDialog
        v-model:open="attachOpen"
        :detail="detail"
        :game="game"
        :busy="busy"
        :error="dialogError"
        @attach="engine.attachGame"
      />
      <LeaguePlayerDialog
        v-model:open="playerOpen"
        :player="editingPlayer"
        :game="game"
        :busy="busy"
        :error="dialogError"
        @save="engine.savePlayer"
      />
      <LeagueConfirmDialog
        v-model:open="deleteMatchOpen"
        :title="`Delete ${matchLabel}?`"
        :description="
          matchToDelete?.session_id
            ? 'The table leaves the league and its result leaves the standings. The life game itself is kept on the life counter.'
            : 'The table leaves the league. No game has been played at it.'
        "
        confirm-label="Delete table"
        :busy="busy"
        :error="dialogError"
        @confirm="engine.confirmDeleteMatch"
      />
      <LeagueConfirmDialog
        v-model:open="deleteLeagueOpen"
        :title="`Delete ${league.name}?`"
        description="The league, its roster, rounds and standings are deleted. Its life games are kept on the life counter."
        confirm-label="Delete league"
        :busy="busy"
        :error="dialogError"
        @confirm="engine.deleteLeague"
      />
    </template>
  </div>
</template>
