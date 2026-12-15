<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import { HeartPulse, Trophy } from '@lucide/vue'
import { RouterLink, useRouter } from 'vue-router'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import LeagueRow from '@/components/leagues/LeagueRow.vue'
import NewLeagueDialog from '@/components/leagues/NewLeagueDialog.vue'
import { useGameName } from '@/composables/useCatalog'
import { useCreateLeagueMutation, useLeaguesQuery } from '@/composables/useLeagues'
import { ApiError } from '@/lib/api'
import type { NewLeagueBody } from '@/lib/api/leagues'
import { errorSentence, isLeagueFinished } from '@/lib/leagues'
import { leaguePath, leaguesPath, lifePath, toolsPath } from '@/lib/tools'
import { usePageMeta } from '@/lib/seo'

// The leagues landing: the leagues you're running (open ones first), and starting a new one.
// Each league's games are played on the life counter; this page only organises them.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')

const router = useRouter()
const gameName = useGameName(game)

const { data, isPending, isLoadingError, isRefetchError } = useLeaguesQuery(game)
const leagues = computed(() => data.value?.data ?? [])
const open = computed(() => leagues.value.filter((league) => !isLeagueFinished(league)))
const finished = computed(() => leagues.value.filter(isLeagueFinished))

const create = useCreateLeagueMutation()
const dialogOpen = ref(false)
const createError = ref<string | null>(null)

async function createLeague(body: NewLeagueBody) {
  createError.value = null
  try {
    const detail = await create.mutateAsync({ game: game.value, body })
    dialogOpen.value = false
    await router.push(leaguePath(game.value, detail.league.id))
  } catch (error) {
    createError.value =
      error instanceof ApiError ? errorSentence(error.message) : "Couldn't create the league."
  }
}

const crumbs = computed(() => [
  { label: 'Home', to: '/' },
  { label: 'Tools', to: '/tools' },
  { label: gameName.value, to: toolsPath(game.value) },
  { label: 'Leagues' },
])

usePageMeta({
  title: () => `${gameName.value} leagues`,
  canonicalPath: () => leaguesPath(game.value),
  noindex: true,
})
</script>

<template>
  <div class="mx-auto max-w-4xl px-4 py-8">
    <PageBreadcrumbs :items="crumbs" />

    <header class="mb-6 flex flex-wrap items-start justify-between gap-4">
      <div>
        <h1 class="flex items-center gap-2 text-3xl font-semibold tracking-tight">
          <Trophy class="size-7" aria-hidden="true" />
          Leagues
        </h1>
        <p class="text-muted-foreground mt-2">
          Pair rounds for your pod or league, play each table on the
          <RouterLink :to="lifePath(game)" class="hover:text-foreground underline"
            >life counter</RouterLink
          >, and the standings and deck win rates keep themselves.
        </p>
      </div>
      <NewLeagueDialog
        v-model:open="dialogOpen"
        :game="game"
        :busy="create.isPending.value"
        :error="createError"
        @update:open="createError = null"
        @create="createLeague"
      />
    </header>

    <StaleNotice
      v-if="isRefetchError"
      label="Couldn't refresh — showing your last loaded leagues."
    />

    <LoadingRow v-if="isPending" label="Loading your leagues…" />
    <p v-else-if="isLoadingError" class="text-destructive py-12">
      Couldn't load your leagues. Please retry.
    </p>

    <template v-else-if="leagues.length">
      <section v-if="open.length" class="mb-8">
        <h2 class="mb-3 text-sm font-medium">Running</h2>
        <div class="space-y-2">
          <LeagueRow v-for="league in open" :key="league.id" :league="league" :game="game" />
        </div>
      </section>
      <section v-if="finished.length">
        <h2 class="mb-3 text-sm font-medium">Finished</h2>
        <div class="space-y-2">
          <LeagueRow v-for="league in finished" :key="league.id" :league="league" :game="game" />
        </div>
      </section>
    </template>

    <div v-else class="bg-card rounded-xl border p-8 text-center">
      <div class="bg-muted mx-auto grid size-12 place-items-center rounded-lg">
        <HeartPulse class="size-6" aria-hidden="true" />
      </div>
      <p class="mt-4 font-medium">No leagues yet</p>
      <p class="text-muted-foreground mx-auto mt-2 max-w-sm text-sm">
        Create one with your playgroup's names. Each round's tables start a game on the life
        counter, and finishing a game updates the standings.
      </p>
    </div>
  </div>
</template>
