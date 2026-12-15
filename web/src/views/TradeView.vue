<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import { ArrowLeftRight, UserCircle } from '@lucide/vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import SegmentedToggle from '@/components/shared/SegmentedToggle.vue'
import TradeMatchList from '@/components/trade/TradeMatchList.vue'
import TradeSuggestionPanel from '@/components/trade/TradeSuggestionPanel.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'
import { useGameName } from '@/composables/useCatalog'
import { useTradeMatcher } from '@/composables/useTrade'
import { usePageMeta } from '@/lib/seo'
import { TRADE_MODES } from '@/lib/trade'

// The trade matcher: your wish list against a friend's public collection, and their public
// wish list against your collection, with a trade suggested that is fair on price. Every
// number is the server's (`GET /api/wishlist/{game}/trade/{handle}`); the engine — URL state,
// the handle box, the read — is `useTradeMatcher`, the wording `lib/trade.ts`.
const props = defineProps<{ game: string; handle?: string }>()
const game = computed(() => props.game)
const gameName = useGameName(game)

const {
  handle,
  invalidHandle,
  mode,
  draft,
  draftError,
  submit,
  query,
  matches,
  loading,
  errorKind,
  friendHandle,
  friend,
} = useTradeMatcher(
  game,
  computed(() => props.handle),
)

const modeHint = computed(() => TRADE_MODES.find((m) => m.value === mode.value)?.hint ?? '')

usePageMeta({
  title: computed(() =>
    friend.value
      ? `Trade with ${friend.value} — ${gameName.value}`
      : `Find a trade — ${gameName.value}`,
  ),
  noindex: true,
})
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <PageBreadcrumbs
      :items="[
        { label: 'Wish list', to: '/wishlist' },
        { label: gameName, to: `/wishlist/${game}` },
        { label: 'Find a trade' },
      ]"
    />

    <header class="mb-6 max-w-3xl">
      <h1 class="flex items-center gap-2 text-3xl font-semibold tracking-tight">
        <ArrowLeftRight class="size-7" aria-hidden="true" /> Find a trade
      </h1>
      <p class="text-muted-foreground mt-2">
        Match your {{ gameName }} wish list against a friend’s public collection — and their public
        wish list against yours — and get a suggested trade that’s fair on price.
      </p>
    </header>

    <!-- Who to trade with, and how strictly a want is matched. -->
    <div class="mb-6 flex flex-col gap-4 lg:flex-row lg:items-start lg:justify-between">
      <form class="w-full max-w-md" @submit.prevent="submit">
        <label for="trade-handle" class="mb-1.5 block text-sm font-medium">Friend’s handle</label>
        <div class="flex gap-2">
          <Input
            id="trade-handle"
            v-model="draft"
            placeholder="alice-0001 or a profile link"
            autocomplete="off"
            spellcheck="false"
            :aria-invalid="draftError ? true : undefined"
            :aria-describedby="draftError ? 'trade-handle-error' : undefined"
            data-testid="trade-handle"
          />
          <Button type="submit" class="shrink-0">Match</Button>
        </div>
        <p
          v-if="draftError"
          id="trade-handle-error"
          class="text-destructive mt-1.5 text-sm"
          role="alert"
        >
          {{ draftError }}
        </p>
      </form>

      <div class="lg:text-right">
        <SegmentedToggle v-model="mode" :options="TRADE_MODES" label="Matching mode" />
        <p class="text-muted-foreground mt-1.5 text-xs">{{ modeHint }}</p>
      </div>
    </div>

    <p v-if="!handle && !invalidHandle" class="text-muted-foreground py-12 text-center">
      Enter a friend’s handle to see what you could trade. Their {{ gameName }} collection must be
      public; their wish list too, for what they’d want back.
    </p>
    <p v-else-if="invalidHandle" class="text-muted-foreground py-12 text-center">
      That link doesn’t name a handle. Handles look like <span class="font-mono">alice-0001</span>.
    </p>

    <div v-else-if="errorKind === 'self'" class="py-12 text-center" data-testid="trade-self">
      <p class="font-medium">That’s your own handle.</p>
      <p class="text-muted-foreground mt-1">
        A trade needs two people — enter a friend’s handle instead.
      </p>
    </div>
    <div
      v-else-if="errorKind === 'not_found'"
      class="py-12 text-center"
      data-testid="trade-not-found"
    >
      <p class="font-medium">No public {{ gameName }} collection for {{ handle }}.</p>
      <p class="text-muted-foreground mt-1">
        Check the handle, or ask them to make their {{ gameName }} collection public.
      </p>
    </div>
    <p v-else-if="errorKind === 'failed'" class="text-destructive py-8">
      Couldn’t work out the trade. Please retry.
    </p>

    <div v-else-if="loading" class="space-y-6" aria-busy="true" aria-label="Matching…">
      <Skeleton class="h-56 w-full rounded-xl" />
      <div class="grid gap-6 lg:grid-cols-2">
        <Skeleton class="h-72 w-full rounded-xl" />
        <Skeleton class="h-72 w-full rounded-xl" />
      </div>
    </div>

    <template v-else-if="matches">
      <StaleNotice
        v-if="query.isRefetchError.value"
        label="Couldn't refresh — showing the last match."
      />
      <p class="text-muted-foreground mb-3 flex items-center gap-1.5 text-sm">
        <UserCircle class="size-4" aria-hidden="true" />
        Trading with
        <RouterLink :to="`/u/${friendHandle}`" class="text-foreground font-medium hover:underline">
          {{ friendHandle }}
        </RouterLink>
      </p>

      <TradeSuggestionPanel :game="game" :matches="matches" :friend="friend" class="mb-8" />

      <div class="grid gap-8 lg:grid-cols-2">
        <TradeMatchList
          :game="game"
          :side="matches.receive"
          direction="receive"
          title="They have what you want"
          :friend="friend"
          :mode="matches.mode"
        />
        <TradeMatchList
          :game="game"
          :side="matches.give"
          direction="give"
          title="You have what they want"
          :friend="friend"
          :mode="matches.mode"
        />
      </div>
    </template>
  </div>
</template>
