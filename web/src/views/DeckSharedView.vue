<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink, useRoute } from 'vue-router'
import { ArrowLeft, ArrowLeftRight, Layers, ShoppingCart } from '@lucide/vue'
import { buttonVariants } from '@/components/ui/button'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import CardTile from '@/components/cards/CardTile.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import DeckNameChips from '@/components/decks/DeckNameChips.vue'
import { useGamesQuery } from '@/composables/useCatalog'
import { useSharedCardsQuery } from '@/composables/useSharedCards'
import { SCOPE_ALL, SCOPE_DECKS, useSharedScope } from '@/composables/useSharedScope'
import { sharedTotalsLine } from '@/lib/sharedCards'
import { usePageMeta } from '@/lib/seo'
import { useAuthStore } from '@/stores/auth'

// **Shared between decks** (issue #762): the cards you own that two or more of your decks run
// in more copies between them than you hold — the copies that have to move between decks, or
// be proxied, to play them all. The cards-needed list's other half: that page is what to buy,
// this one is what you already own but can't sleeve everywhere at once. Every number is the
// server's (`GET /api/decks/{game}/shared-cards`); the scope engine is `useSharedScope`.
const props = defineProps<{ game: string }>()
const game = computed(() => props.game)
const auth = useAuthStore()
const route = useRoute()

const { data: games } = useGamesQuery()
const gameName = computed(
  () => games.value?.data.find((g) => g.id === props.game)?.name ?? props.game.toUpperCase(),
)

const { scope, selection, folders, decks, pickedIds, picking, awaitingPick, toggleDeck } =
  useSharedScope(game)

const sharedQuery = useSharedCardsQuery(game, scope, {
  enabled: computed(() => !awaitingPick.value),
})
const result = computed(() => (awaitingPick.value ? undefined : sharedQuery.data.value))
const shared = computed(() => result.value?.data ?? [])
const summaryLine = computed(() =>
  result.value ? sharedTotalsLine(result.value.totals, result.value.deck_count) : '',
)
// A folder or deck id that isn't the caller's is a 404 — worded as such, not as an outage.
const scopeMiss = computed(
  () =>
    scope.value.kind !== 'all' &&
    sharedQuery.isLoadingError.value &&
    sharedQuery.error.value?.status === 404,
)

const folderName = computed(() => result.value?.folder?.name ?? null)
usePageMeta({
  title: computed(() => `Shared between decks — ${gameName.value} decks`),
  noindex: true,
})
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <!-- Signed-out: prompt in place rather than bouncing to /login. -->
    <div
      v-if="auth.sessionResolved && !auth.isAuthenticated"
      class="mx-auto max-w-md py-16 text-center"
    >
      <div class="bg-muted mx-auto flex size-12 items-center justify-center rounded-lg">
        <Layers class="size-6" aria-hidden="true" />
      </div>
      <h1 class="mt-4 text-xl font-semibold">Sign in to see the cards your decks share</h1>
      <p class="text-muted-foreground mt-2">
        This compares your {{ gameName }} decks against your collection to show the cards they fight
        over. Sign in to view it.
      </p>
      <div class="mt-6 flex justify-center gap-3">
        <RouterLink
          :class="buttonVariants()"
          :to="{ path: '/login', query: { redirect: route.fullPath } }"
          >Sign in</RouterLink
        >
      </div>
    </div>

    <template v-else>
      <RouterLink
        :to="`/decks/${game}`"
        class="text-muted-foreground hover:text-foreground mb-3 inline-flex md:hidden items-center gap-1 text-sm"
      >
        <ArrowLeft class="size-4" /> All decks
      </RouterLink>

      <header class="mb-5 flex flex-wrap items-start justify-between gap-3">
        <div class="min-w-0 flex-1 basis-80 max-w-3xl">
          <h1 class="flex items-center gap-2 text-2xl font-semibold tracking-tight">
            <ArrowLeftRight class="size-6" aria-hidden="true" /> Shared between decks
          </h1>
          <p class="text-muted-foreground mt-1 text-sm">
            Cards you own that your decks run in more copies than you have — they move between
            decks, or one of the decks needs a proxy.
            <RouterLink
              :to="`/decks/${game}/needed`"
              class="hover:text-foreground inline-flex items-center gap-1 underline"
            >
              <ShoppingCart class="size-3.5" aria-hidden="true" />Cards needed
            </RouterLink>
          </p>
          <p class="text-muted-foreground mt-1 text-xs">
            Any printing counts, and regular and foil copies count together. Maybeboards are left
            out; sideboards count.
          </p>
        </div>

        <!-- Which decks to compare: all of them, a folder, or a hand-picked few. -->
        <Select v-model="selection">
          <SelectTrigger class="w-full sm:w-64" aria-label="Decks to compare">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem :value="SCOPE_ALL">All decks</SelectItem>
            <SelectItem v-for="f in folders" :key="f.id" :value="`folder:${f.id}`">
              Folder: {{ f.name }}
            </SelectItem>
            <SelectItem :value="SCOPE_DECKS">Choose decks…</SelectItem>
          </SelectContent>
        </Select>
      </header>

      <!-- The hand-picked scope: each deck a pressed/unpressed chip. -->
      <div
        v-if="picking"
        class="mb-5 flex flex-wrap gap-1.5"
        role="group"
        aria-label="Decks to compare"
      >
        <button
          v-for="deck in decks"
          :key="deck.id"
          type="button"
          class="rounded-md border px-2 py-1 text-sm transition"
          :class="
            pickedIds.includes(deck.id)
              ? 'bg-primary text-primary-foreground border-primary'
              : 'text-muted-foreground hover:text-foreground'
          "
          :aria-pressed="pickedIds.includes(deck.id)"
          @click="toggleDeck(deck.id)"
        >
          {{ deck.name }}
        </button>
      </div>

      <StaleNotice
        v-if="sharedQuery.isRefetchError.value"
        label="Couldn't refresh — showing the last comparison."
      />

      <p v-if="awaitingPick" class="text-muted-foreground py-16 text-center">
        Pick two or more decks to see which cards they would fight over.
      </p>
      <LoadingRow v-else-if="sharedQuery.isPending.value" label="Comparing your decks…" />
      <p v-else-if="scopeMiss" class="text-muted-foreground py-16 text-center">
        {{ scope.kind === 'folder' ? 'That folder' : 'One of those decks' }} isn't one of yours.
        <RouterLink :to="`/decks/${game}/shared`" class="hover:text-foreground underline">
          Compare every deck
        </RouterLink>
      </p>
      <p v-else-if="sharedQuery.isLoadingError.value" class="text-destructive py-8">
        Couldn't compare your decks. Please retry.
      </p>
      <p
        v-else-if="result && result.deck_count < 2"
        class="text-muted-foreground py-16 text-center"
      >
        <template v-if="scope.kind === 'folder'">
          {{ folderName ?? 'This folder' }} holds fewer than two decks, so nothing in it is shared.
        </template>
        <template v-else-if="scope.kind === 'decks'">
          Pick at least one more deck — a card is only shared between two or more.
        </template>
        <template v-else>
          A card can only be shared between two or more decks — you have
          {{ result.deck_count === 0 ? 'no' : 'one' }} {{ gameName }} deck so far.
        </template>
      </p>
      <p v-else-if="shared.length === 0" class="text-muted-foreground py-16 text-center">
        No card is fighting over copies — every card you own can sit in
        {{ folderName ? `all the decks in ${folderName}` : 'all of these decks' }} at once.
      </p>

      <template v-else>
        <p class="text-muted-foreground mb-4 text-sm tabular-nums">
          {{ summaryLine }}<template v-if="folderName"> in {{ folderName }}</template>
        </p>
        <div class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-6">
          <div v-for="entry in shared" :key="entry.card.id">
            <CardTile :game="game" :card="entry.card">
              <template #badge>
                <span
                  class="bg-warning text-warning-foreground absolute top-1.5 right-1.5 z-20 inline-flex cursor-default items-center gap-0.5 rounded-md px-1.5 py-0.5 text-xs font-medium shadow select-none"
                  :title="`You own ${entry.owned} and these decks run ${entry.required} between them`"
                >
                  {{ entry.short_by }} short
                </span>
              </template>
            </CardTile>
            <p class="text-muted-foreground mt-1 text-xs tabular-nums">
              decks run {{ entry.required }} · own {{ entry.owned }}
            </p>
            <!-- Every deck fighting over the copies, with how many each runs. -->
            <DeckNameChips :game="game" :decks="entry.decks" />
          </div>
        </div>
      </template>
    </template>
  </div>
</template>
