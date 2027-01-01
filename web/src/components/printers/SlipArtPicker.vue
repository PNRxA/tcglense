<script setup lang="ts">
import { computed, nextTick, ref, useId, useTemplateRef } from 'vue'
import { ImagePlus, LoaderCircle, Search, X } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import SlipArtThumb from '@/components/printers/SlipArtThumb.vue'
import { useSlipArtSearch } from '@/composables/useSlipArtSearch'
import type { Card } from '@/lib/api'
import { slipArtFromCard, slipArtPrinting, type SlipArtChoice } from '@/lib/printerSlips'

// The custom token's optional art: nothing chosen, a card's art chosen (change / remove), or
// the search for one, open in place — a card name, one thumbnail per artwork. The engine is
// `useSlipArtSearch`. It sits inside the print form, so Enter in the search must never submit
// it (that would print), and Escape closes the search before it closes the dialog.
const props = defineProps<{
  /** What the search starts from: the token's name, or the card it copies. */
  suggestion: string
}>()
const art = defineModel<SlipArtChoice | null>({ required: true })

// The only game with a card catalog to take art from.
const GAME = 'mtg'

const id = useId()
const searching = ref(false)
const term = ref('')
const search = useSlipArtSearch(GAME, term, searching)

const root = useTemplateRef<HTMLElement>('root')
/** Move focus to the control a state opens on, so a keyboard user is never left on a control
 *  that has gone. */
async function focusOn(name: 'search' | 'choose') {
  await nextTick()
  root.value?.querySelector<HTMLElement>(`[data-focus="${name}"]`)?.focus()
}

function openSearch() {
  if (!term.value.trim()) term.value = props.suggestion.trim()
  searching.value = true
  focusOn('search')
}
function retry() {
  search.retry()
  // The button goes once the search answers.
  focusOn('search')
}
function closeSearch() {
  searching.value = false
  focusOn('choose')
}
function pick(card: Card) {
  art.value = slipArtFromCard(GAME, card)
  closeSearch()
}
function remove() {
  art.value = null
  focusOn('choose')
}

const status = computed(() => {
  if (search.error.value) return null
  if (!search.on.value) return 'Type at least two letters of a card’s name.'
  if (search.pending.value) return null
  if (search.hits.value.length === 0) return 'No art matches that.'
  return null
})
</script>

<template>
  <div ref="root" role="group" :aria-labelledby="`${id}-label`" class="space-y-1.5">
    <div class="flex items-baseline justify-between gap-2">
      <span :id="`${id}-label`" class="text-sm leading-none font-medium select-none">Art</span>
      <span v-if="!art && !searching" class="text-muted-foreground text-xs">Optional</span>
    </div>

    <div
      v-if="searching"
      class="space-y-2 rounded-lg border p-3"
      @keydown.esc.stop.prevent="closeSearch"
    >
      <div class="flex items-center gap-2">
        <div class="relative min-w-0 flex-1">
          <Search
            class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"
            aria-hidden="true"
          />
          <Input
            v-model="term"
            data-focus="search"
            class="pl-8"
            type="search"
            enterkeyhint="search"
            autocomplete="off"
            placeholder="Any card’s name"
            aria-label="Search card art by card name"
            @keydown.enter.prevent
          />
        </div>
        <Button type="button" variant="outline" size="sm" class="h-9" @click="closeSearch">
          Cancel
        </Button>
      </div>

      <div v-if="search.error.value" class="flex items-center gap-2">
        <p class="text-destructive text-xs" role="alert">{{ search.error.value }}</p>
        <Button
          v-if="search.canRetry.value"
          type="button"
          variant="outline"
          size="sm"
          :disabled="search.retrying.value"
          @click="retry"
        >
          <LoaderCircle v-if="search.retrying.value" class="size-4 animate-spin" />
          Try again
        </Button>
      </div>
      <p v-else-if="status" class="text-muted-foreground text-xs" role="status">{{ status }}</p>
      <p
        v-else-if="search.pending.value"
        class="text-muted-foreground flex items-center gap-2 text-xs"
      >
        <LoaderCircle class="size-3.5 animate-spin" aria-hidden="true" /> Searching…
      </p>
      <div
        v-if="!search.error.value && !search.pending.value && search.hits.value.length > 0"
        class="max-h-72 space-y-2 overflow-y-auto overscroll-contain"
        :aria-busy="search.stale.value"
      >
        <ul
          class="grid grid-cols-2 gap-2 p-0.5 transition-opacity sm:grid-cols-3"
          :class="search.stale.value ? 'opacity-60' : ''"
        >
          <li v-for="card in search.hits.value" :key="card.id" class="min-w-0">
            <button
              type="button"
              class="hover:border-ring/60 focus-visible:ring-ring/50 aria-pressed:border-primary block w-full rounded-lg border p-1 text-left transition-colors outline-none focus-visible:ring-[3px]"
              :aria-pressed="card.id === art?.cardId"
              @click="pick(card)"
            >
              <SlipArtThumb :game="GAME" :card-id="card.id" />
              <span class="mt-1 block truncate px-0.5 text-xs font-medium" :title="card.name">
                {{ card.name }}
              </span>
              <span
                class="text-muted-foreground block truncate px-0.5 text-xs"
                :title="card.set_name"
              >
                {{ card.set_code.toUpperCase() }} #{{ card.collector_number }}
                <span class="sr-only">{{ card.set_name }}</span>
              </span>
            </button>
          </li>
        </ul>
        <p v-if="search.moreFailed.value" class="text-destructive text-center text-xs" role="alert">
          Couldn’t load more art. Please try again.
        </p>
        <Button
          v-if="search.hasMore.value"
          type="button"
          variant="ghost"
          size="sm"
          class="w-full"
          :disabled="search.loadingMore.value"
          @click="search.loadMore"
        >
          <LoaderCircle v-if="search.loadingMore.value" class="size-4 animate-spin" />
          Show more art
        </Button>
      </div>
    </div>

    <div v-else-if="art" class="flex items-center gap-3 rounded-lg border p-2">
      <SlipArtThumb :game="art.game" :card-id="art.cardId" class="w-16 shrink-0 sm:w-20" />
      <div class="min-w-0 flex-1">
        <p class="line-clamp-2 text-sm font-medium break-words">{{ art.name }}</p>
        <p class="text-muted-foreground line-clamp-2 text-xs">{{ slipArtPrinting(art) }}</p>
      </div>
      <div class="flex shrink-0 items-center gap-1">
        <Button
          type="button"
          variant="outline"
          size="sm"
          data-focus="choose"
          aria-label="Change art"
          @click="openSearch"
        >
          Change
        </Button>
        <Button type="button" variant="ghost" size="icon" aria-label="Remove art" @click="remove">
          <X class="size-4" />
        </Button>
      </div>
    </div>

    <Button
      v-else
      type="button"
      variant="outline"
      class="w-full border-dashed"
      data-focus="choose"
      @click="openSearch"
    >
      <ImagePlus class="size-4" /> Use a card’s art
    </Button>
  </div>
</template>
