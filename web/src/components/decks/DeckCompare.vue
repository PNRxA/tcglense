<script setup lang="ts">
import { computed, ref, toRef, watch } from 'vue'
import { RouterLink, useRoute, useRouter } from 'vue-router'
import { ArrowRightLeft, GitCompareArrows } from '@lucide/vue'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import UpdatingCue from '@/components/cards/UpdatingCue.vue'
import DeckDiffView from '@/components/decks/DeckDiffView.vue'
import { useDeckDiffQuery, useDecksQuery } from '@/composables/useDecks'
import { summaryLabel } from '@/lib/deckDiff'

// **Compare with another deck** (issue #674): what changed between this deck and another of
// the owner's — the question that follows "make a v2" the moment there is one.
//
// Every number here is the server's (`GET /api/decks/{game}/{deck_id}/diff/{other_id}`),
// folded by card *name* across printings and finishes, so a printing swap is not a change
// and a playset split across two arts is one card. The panel only chooses which deck to
// compare with and how to lay the answer out:
//
// * **The picked deck rides the URL** (`?compare=<id>`), so a comparison is a link the owner
//   can come back to or hand to a second tab. The first pick *pushes* a history entry (so
//   Back returns to the un-compared page), a re-pick *replaces* it (stepping through decks
//   shouldn't stack entries — the house idiom, see CardDetailDialog), and the picker's
//   "No comparison" item clears it. An id the list doesn't offer — a deck since deleted, or
//   never this user's — is treated as no pick once the list has loaded, so the picker and the
//   panel can't disagree about whether anything is being compared.
// * **The body is `DeckDiffView`** (shared with the History panel's snapshot diff, issue #764):
//   two layouts of one response, by section and whole deck. The header summary here always
//   counts the whole-deck fold, which leaves maybeboards out (issue #570).
const props = defineProps<{
  game: string
  deckId: number
}>()

const game = toRef(props, 'game')
const deckId = toRef(props, 'deckId')

const route = useRoute()
const router = useRouter()

// The other decks in this game — everything but the deck on screen. The list is the same
// `['decks', game]` entry the deck index reads, so it's usually already cached.
const decksQuery = useDecksQuery(game)
const others = computed(() =>
  (decksQuery.data.value?.data ?? []).filter((deck) => deck.id !== props.deckId),
)

/** The `?compare=` id, or null when absent or not a positive integer. */
function idFromQuery(value: unknown): number | null {
  const raw = Array.isArray(value) ? value[0] : value
  if (typeof raw !== 'string' || !/^\d+$/.test(raw)) return null
  const id = Number(raw)
  return id > 0 && id !== props.deckId ? id : null
}

const requestedId = ref<number | null>(idFromQuery(route.query.compare))
watch(
  () => route.query.compare,
  (value) => {
    requestedId.value = idFromQuery(value)
  },
)

// The pick the panel acts on: the requested id, narrowed to one the picker can offer — but
// only once the deck list has actually loaded. Judging it against a pending or failed fetch
// would silently drop a perfectly valid comparison on a slow connection.
const otherId = computed<number | null>(() => {
  const id = requestedId.value
  if (id == null) return null
  if (!decksQuery.isSuccess.value) return id
  return others.value.some((deck) => deck.id === id) ? id : null
})

/** The Select's sentinel for "nothing picked" — reka-ui refuses an empty item value, so the
 *  clearing item carries a word instead, as `DeckPickerField`'s "No deck" does. */
const NONE = 'none'

/** The Select's string model: `''` while nothing is picked, so the trigger shows its
 *  placeholder rather than the clearing item's label. */
const selection = computed({
  get: () => (otherId.value == null ? '' : String(otherId.value)),
  set: (value: string) => {
    const id = /^\d+$/.test(value) ? Number(value) : null
    const query = { ...route.query }
    if (id == null) delete query.compare
    else query.compare = String(id)
    // Push when a comparison starts (Back then returns to the plain deck page); replace when
    // it changes or clears, so re-picking within one visit doesn't stack history entries.
    const starting = otherId.value == null && id != null
    void (starting ? router.push({ query }) : router.replace({ query }))
  },
})

const otherIdForQuery = computed(() => otherId.value ?? 0)
const enabled = computed(() => otherId.value != null)
const diffQuery = useDeckDiffQuery(game, deckId, otherIdForQuery, enabled)
const diff = computed(() => (enabled.value ? diffQuery.data.value : undefined))
// Held here, not in `DeckDiffView` (which unmounts while a new comparison loads), so picking
// another deck keeps the "By section" / "Whole deck" choice.
const layout = ref<'sections' | 'deck'>('sections')
const pending = computed(() => enabled.value && diffQuery.isPending.value)
const updating = computed(() => enabled.value && diffQuery.isFetching.value && !pending.value)
</script>

<template>
  <Card class="mt-6 gap-3 py-4" :aria-busy="updating || undefined">
    <CardHeader class="pb-0">
      <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <CardTitle class="flex items-center gap-2 text-base">
          <GitCompareArrows class="size-4" aria-hidden="true" /> Compare with another deck
        </CardTitle>
        <!-- The picker is a plain select: a user has a few decks, not a searchable list. -->
        <Select v-if="others.length" v-model="selection">
          <SelectTrigger class="w-full sm:w-64" aria-label="Deck to compare with">
            <SelectValue placeholder="Pick a deck…" />
          </SelectTrigger>
          <SelectContent>
            <SelectItem :value="NONE">No comparison</SelectItem>
            <SelectItem v-for="other in others" :key="other.id" :value="String(other.id)">
              {{ other.name }}
              <span class="text-muted-foreground tabular-nums">
                · {{ other.card_count }} card{{ other.card_count === 1 ? '' : 's' }}</span
              >
            </SelectItem>
          </SelectContent>
        </Select>
      </div>
      <p class="text-muted-foreground text-xs" aria-live="polite">
        <template v-if="updating"><UpdatingCue label="Recomparing…" /></template>
        <template v-else-if="diff">
          <span class="font-medium">{{ diff.base.name }}</span>
          <ArrowRightLeft class="mx-1 inline size-3 align-[-2px]" aria-hidden="true" />
          <RouterLink :to="`/decks/${game}/${diff.other.id}`" class="font-medium underline">{{
            diff.other.name
          }}</RouterLink>
          · {{ summaryLabel(diff.summary) }}
        </template>
        <template v-else-if="!others.length && !decksQuery.isPending.value">
          Duplicate this deck (in the settings menu) to make a version you can compare against.
        </template>
        <template v-else>
          What changed between this deck and another of yours — added, removed, and count or finish
          changes, by card.
        </template>
      </p>
    </CardHeader>

    <CardContent v-if="enabled" class="space-y-4">
      <p v-if="pending" class="text-muted-foreground text-sm">
        <UpdatingCue label="Comparing…" />
      </p>
      <!-- `isLoadingError`, not `isError` (issue #622): a hiccuped refetch keeps the last
        comparison and says so above it rather than blanking the panel. -->
      <p v-else-if="diffQuery.isLoadingError.value" class="text-muted-foreground text-sm">
        Couldn't compare these decks.
      </p>
      <template v-else-if="diff">
        <StaleNotice
          v-if="diffQuery.isRefetchError.value"
          label="Couldn't refresh — showing the comparison as it last loaded."
        />
        <DeckDiffView v-model:layout="layout" :game="game" :diff="diff" />
      </template>
    </CardContent>
  </Card>
</template>
