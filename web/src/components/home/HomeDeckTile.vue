<script setup lang="ts">
import { computed } from 'vue'
import { BookCopy } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import DeckIdentity from '@/components/decks/DeckIdentity.vue'
import { useCurrency } from '@/composables/useCurrency'
import { useImageLoad } from '@/composables/useImageLoad'
import { cardImageUrl, type Deck } from '@/lib/api'

// One recent deck on Home: its commander's art (a plain icon for a deck without one), then the
// same facts the deck list's tile states. A link and nothing else — moving and deleting stay on
// the deck list.
const props = defineProps<{ deck: Deck }>()
const money = useCurrency()
const value = computed(() => money.formatUsd(props.deck.value_usd))
const artId = computed(() => props.deck.commanders[0]?.card_id)
const { el, loaded, failed, onLoad, onError } = useImageLoad(() => [artId.value])
</script>

<template>
  <RouterLink
    :to="`/decks/${deck.game}/${deck.id}`"
    class="hover:border-primary/50 focus-visible:ring-ring/50 flex h-full overflow-hidden rounded-lg border transition-colors outline-none focus-visible:ring-3 sm:flex-col"
  >
    <span
      class="bg-muted text-muted-foreground flex w-24 shrink-0 items-center justify-center overflow-hidden sm:aspect-[2/1] sm:w-full"
    >
      <img
        v-if="artId && !failed"
        ref="el"
        :src="cardImageUrl(deck.game, artId, 'art_crop')"
        alt=""
        loading="lazy"
        class="size-full object-cover transition-opacity duration-500 ease-out motion-reduce:transition-none"
        :class="loaded ? 'opacity-100' : 'opacity-0'"
        @load="onLoad"
        @error="onError"
      />
      <BookCopy v-else class="size-6" aria-hidden="true" />
    </span>
    <span class="block min-w-0 flex-1 p-3">
      <span class="block truncate text-sm font-medium" :title="deck.name">{{ deck.name }}</span>
      <DeckIdentity :deck="deck" />
      <span class="text-muted-foreground mt-1 block text-xs">
        {{ deck.card_count }} card{{ deck.card_count === 1 ? '' : 's' }}
        <template v-if="deck.format"> · {{ deck.format }}</template>
        <span v-if="value" class="tabular-nums"> · {{ value }}</span>
      </span>
    </span>
  </RouterLink>
</template>
