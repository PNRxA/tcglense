<script setup lang="ts">
import { computed, ref } from 'vue'
import { useQuery } from '@tanstack/vue-query'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { cardImageUrl, previewCards } from '@/lib/api'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { PLAY_TOKEN_COUNT_MAX } from '@/lib/playTable'
import {
  TOKEN_QUICK_PICKS,
  quickPickFor,
  tokenFromCard,
  tokenFromText,
  tokenSearchQuery,
  type TokenSearchMode,
} from '@/lib/playTokens'
import type { Card } from '@/lib/api'

// Making a token — the one thing at a manual table that has no card to move.
//
// Two ways in, because tokens come in two kinds. Most have a **printing**: a 1/1 white Soldier
// exists in the catalog with art, and finding it is a normal card search. Some don't — the
// ones a card invents on the spot, the ones nobody has the token for — so "Write one out"
// builds a text card from four fields. Both end in the same `create_token`; the difference is
// whether a `card_id` rides along, and therefore whether the table draws art or draws text.
//
// The search has three scopes (`lib/playTokens.ts` says which query each runs and why):
// ordinary tokens (the fast default), emblems / dungeons / helper cards (The Monarch, The
// Ring, Day // Night — none of them typed "Token"), and any card, for a token copy of
// something that isn't on the table. It reads the count-free preview: the grid shows a
// dozen rows and never a total, and the "any card" scope would otherwise count the catalog.
//
// Count is capped at the engine's own limit rather than left open: twenty is already a
// Sliver deck's worst turn, and an uncapped number field on a shared table is an accident
// waiting to happen.
const table = usePlayTableContext()

type Mode = TokenSearchMode | 'text'
const MODES: { id: Mode; label: string }[] = [
  { id: 'token', label: 'Find a printing' },
  { id: 'helper', label: 'Emblems & helpers' },
  { id: 'card', label: 'Copy any card' },
  { id: 'text', label: 'Write one out' },
]
const PLACEHOLDER: Record<TokenSearchMode, string> = {
  token: 'Soldier, Treasure, Beast…',
  helper: 'Monarch, emblem, dungeon…',
  card: 'Any card name…',
}

const mode = ref<Mode>('token')
const term = ref('')
const count = ref(1)

const name = ref('')
const typeLine = ref('Token Creature')
const powerToughness = ref('1/1')
const colors = ref('')

const searchMode = computed<TokenSearchMode>(() => (mode.value === 'text' ? 'token' : mode.value))
const trimmed = computed(() => term.value.trim())
const search = useQuery({
  // The mode and term ride *inside* the key as computeds, so the query re-runs as either
  // changes.
  queryKey: ['play', 'tokens', computed(() => table.store.game), searchMode, trimmed],
  queryFn: ({ signal }) =>
    previewCards(
      table.store.game,
      { q: tokenSearchQuery(searchMode.value, trimmed.value), limit: 12 },
      signal,
    ),
  enabled: computed(() => mode.value !== 'text' && trimmed.value.length >= 2),
  staleTime: 5 * 60_000,
})

const results = computed<Card[]>(() => search.data.value?.data ?? [])
/** The text card a helper search falls back to when the catalog has no printing of it. */
const fallback = computed(() => {
  const pick = quickPickFor(trimmed.value)
  return pick ? { name: pick.name, typeLine: pick.typeLine } : { name: trimmed.value, typeLine: '' }
})

function createFromCard(card: Card) {
  table.send(tokenFromCard(card, count.value))
  close()
}

function sendText(fields: Parameters<typeof tokenFromText>[0]) {
  const action = tokenFromText(fields, count.value)
  if (!action) return
  table.send(action)
  close()
}

function createFromText() {
  sendText({
    name: name.value,
    typeLine: typeLine.value,
    powerToughness: powerToughness.value,
    colors: colors.value,
  })
}

function createFallback() {
  sendText({ ...fallback.value, powerToughness: '', colors: '' })
}

function close() {
  table.tokenOpen.value = false
}
</script>

<template>
  <Dialog :open="table.tokenOpen.value" @update:open="(value: boolean) => !value && close()">
    <DialogContent
      anchor="top"
      class="bg-background flex max-h-[85dvh] w-[min(94vw,44rem)] flex-col rounded-xl border p-5 shadow-xl"
    >
      <DialogTitle>Make a token</DialogTitle>
      <DialogDescription>
        Find the printing, or write one out if the catalog doesn't have it.
      </DialogDescription>

      <div class="mt-3 flex flex-wrap items-center gap-1">
        <div class="flex flex-wrap gap-1" role="group" aria-label="How to make the token">
          <Button
            v-for="option in MODES"
            :key="option.id"
            :variant="mode === option.id ? 'default' : 'outline'"
            size="sm"
            :aria-pressed="mode === option.id"
            @click="mode = option.id"
            >{{ option.label }}</Button
          >
        </div>
        <label class="ml-auto flex items-center gap-1 text-sm">
          <span class="text-muted-foreground">How many</span>
          <Input
            v-model="count"
            type="number"
            min="1"
            :max="PLAY_TOKEN_COUNT_MAX"
            class="h-8 w-16"
            aria-label="How many tokens"
          />
        </label>
      </div>

      <template v-if="mode !== 'text'">
        <p v-if="mode === 'card'" class="text-muted-foreground mt-3 text-sm">
          Makes a <strong class="text-foreground font-medium">token</strong> copy — it stops
          existing when it leaves the battlefield. For a card already on the table, use that card's
          own <em>Make a token copy</em>. A double-faced card is copied as its front face.
        </p>
        <div
          v-if="mode === 'helper'"
          class="mt-3 flex flex-wrap gap-1"
          role="group"
          aria-label="Common helper cards"
        >
          <Button
            v-for="pick in TOKEN_QUICK_PICKS"
            :key="pick.term"
            variant="secondary"
            size="sm"
            @click="term = pick.term"
            >{{ pick.label }}</Button
          >
        </div>
        <Input
          v-model="term"
          class="mt-3"
          :placeholder="PLACEHOLDER[searchMode]"
          :aria-label="mode === 'card' ? 'Card name' : 'Token name'"
        />
        <div class="mt-3 min-h-0 flex-1 overflow-y-auto">
          <p v-if="trimmed.length < 2" class="text-muted-foreground text-sm">
            Type at least two letters.
          </p>
          <p v-else-if="search.isPending.value" class="text-muted-foreground text-sm">Searching…</p>
          <div v-else-if="results.length === 0" class="text-muted-foreground text-sm">
            <template v-if="mode === 'helper'">
              <p>No printing matches that in this catalog.</p>
              <Button class="mt-2" size="sm" variant="outline" @click="createFallback">
                Make “{{ fallback.name }}” as a text card
              </Button>
            </template>
            <p v-else>No printing matches that. Write one out instead.</p>
          </div>
          <ul v-else class="grid grid-cols-[repeat(auto-fill,minmax(7rem,1fr))] gap-3">
            <li v-for="card in results" :key="card.id">
              <button
                type="button"
                class="hover:border-ring/60 w-full rounded-lg border p-1 text-left transition-colors"
                @click="createFromCard(card)"
              >
                <img
                  v-if="card.has_image"
                  :src="cardImageUrl(table.store.game, card.id, 'small')"
                  :alt="card.name"
                  loading="lazy"
                  class="aspect-[61/85] w-full rounded object-contain"
                />
                <span class="mt-1 block truncate text-xs">{{ card.name }}</span>
                <span class="text-muted-foreground block truncate text-[0.65rem]">
                  {{ card.type_line }}
                </span>
              </button>
            </li>
          </ul>
        </div>
      </template>

      <form v-else class="mt-3 grid gap-3 sm:grid-cols-2" @submit.prevent="createFromText">
        <label class="text-sm">
          <span class="mb-1 block">Name</span>
          <Input v-model="name" placeholder="Treasure" />
        </label>
        <label class="text-sm">
          <span class="mb-1 block">Type line</span>
          <Input v-model="typeLine" placeholder="Token Artifact" />
        </label>
        <label class="text-sm">
          <span class="mb-1 block">Power / toughness</span>
          <Input v-model="powerToughness" placeholder="1/1" />
        </label>
        <label class="text-sm">
          <span class="mb-1 block">Colours</span>
          <Input v-model="colors" placeholder="WUBRG" />
        </label>
        <div class="sm:col-span-2">
          <Button type="submit" :disabled="!name.trim()">Make it</Button>
        </div>
      </form>

      <div class="mt-4 flex justify-end">
        <Button variant="outline" @click="close">Cancel</Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
