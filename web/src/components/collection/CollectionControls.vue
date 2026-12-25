<script setup lang="ts">
import { computed, toRef } from 'vue'
import { Check, Loader2, Minus, Plus } from '@lucide/vue'
import { RouterLink, useRoute } from 'vue-router'
import type { Card } from '@/lib/api'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { useCollectionEntryQuery } from '@/composables/useCollection'
import { useWishlistEntryQuery } from '@/composables/useWishlist'
import { useOwnedCountEditor, type CardListTarget } from '@/composables/useOwnedCountEditor'
import { useAuthStore } from '@/stores/auth'

// "How many do I own?" controls for the card-detail page. Reads the current holding
// and lets a signed-in user adjust the regular + foil counts; the route is public,
// so signed-out visitors instead get a sign-in nudge. The debounced/serialized save
// loop lives in useOwnedCountEditor (shared with the grid quick-add control).
// `list` retargets the section at the wish list (issue #167) — "how many do I want to
// buy?" — reading/writing the wish-list counts with its own wording.
const props = withDefaults(defineProps<{ game: string; card: Card; list?: CardListTarget }>(), {
  list: 'collection',
})
const auth = useAuthStore()
const route = useRoute()

const game = toRef(props, 'game')
const cardId = computed(() => props.card.id)
const wishlist = computed(() => props.list === 'wishlist')

// The target list is fixed per instance, so picking the entry hook once at setup is safe.
const entryQuery = wishlist.value
  ? useWishlistEntryQuery(game, cardId)
  : useCollectionEntryQuery(game, cardId)
const seed = computed(() => entryQuery.data.value)
const { regular, foil, adjust, saving, saveError } = useOwnedCountEditor(game, cardId, seed, {
  list: props.list,
})

// Disable the steppers until the initial holding has loaded, so an early click can't
// adjust off a stale zero.
const loading = computed(() => auth.isAuthenticated && entryQuery.isLoading.value)
const owned = computed(() => regular.value + foil.value)
const loginTo = computed(() => ({ path: '/login', query: { redirect: route.fullPath } }))
</script>

<template>
  <section class="bg-card rounded-xl border p-4 shadow-sm">
    <!-- Fixed-height header row. The status beside the heading changes as you edit
      ("Saving…" → "Saved", or the longer failure text), and in the detail page's ~17rem
      left rail the pair can outgrow one line — wrapping the row taller and pushing the
      regular/foil steppers directly below it down mid-edit, which is exactly how a tap
      meant for "Regular +" ends up on "Foil +". `h-5` matches the heading's own line box,
      the status never wraps, and the heading truncates instead (only ever reachable in
      the rare failure state, where the message is what matters). Mirrors the quick-add
      popover's `shrink-0` status. -->
    <div class="mb-3 flex h-5 items-center justify-between gap-2">
      <h2 class="truncate text-sm font-semibold">
        {{ wishlist ? 'Your wish list' : 'Your collection' }}
      </h2>
      <!-- Save status (signed-in only). -->
      <span
        v-if="auth.isAuthenticated"
        class="text-muted-foreground flex shrink-0 items-center gap-1 text-xs whitespace-nowrap"
        aria-live="polite"
      >
        <template v-if="saveError">
          <span class="text-destructive">Couldn't save — retry</span>
        </template>
        <template v-else-if="saving">
          <Loader2 class="size-3.5 animate-spin" />
          Saving…
        </template>
        <template v-else-if="owned > 0">
          <Check class="size-3.5" />
          Saved
        </template>
      </span>
    </div>

    <!-- Session unresolved: a placeholder line stands in until we know whether to show the
         sign-in nudge or the steppers — no flash of "Sign in" at an about-to-resolve user. -->
    <Skeleton v-if="!auth.sessionResolved && !auth.isAuthenticated" class="h-5 w-64" />

    <!-- Signed out (resolved): nudge to sign in (the route is public). -->
    <p v-else-if="!auth.isAuthenticated" class="text-muted-foreground text-sm">
      <RouterLink :to="loginTo" class="text-primary font-medium hover:underline"
        >Sign in</RouterLink
      >
      <template v-if="wishlist"> to keep a wish list of cards you want to buy.</template>
      <template v-else> to track this card in your collection.</template>
    </p>

    <div v-else class="space-y-3">
      <div
        v-for="row in [
          { key: 'quantity' as const, label: 'Regular', value: regular },
          { key: 'foil' as const, label: 'Foil', value: foil },
        ]"
        :key="row.key"
        class="flex items-center justify-between gap-3"
      >
        <span class="text-sm">{{ row.label }}</span>
        <div class="flex items-center gap-2">
          <Button
            variant="outline"
            size="icon"
            class="max-md:size-11"
            :disabled="loading || row.value <= 0"
            :aria-label="`Remove one ${row.label.toLowerCase()} copy`"
            @click="adjust(row.key, -1)"
          >
            <Minus />
          </Button>
          <span class="w-8 text-center text-sm font-medium tabular-nums">{{ row.value }}</span>
          <Button
            variant="outline"
            size="icon"
            class="max-md:size-11"
            :disabled="loading"
            :aria-label="`Add one ${row.label.toLowerCase()} copy`"
            @click="adjust(row.key, 1)"
          >
            <Plus />
          </Button>
        </div>
      </div>

      <p class="text-muted-foreground text-xs">
        <template v-if="owned > 0">
          You {{ wishlist ? 'want' : 'own' }} {{ owned }} {{ owned === 1 ? 'copy' : 'copies' }}.
        </template>
        <template v-else-if="wishlist"> Not on your wish list yet. </template>
        <template v-else> Not in your collection yet. </template>
      </p>
    </div>
  </section>
</template>
