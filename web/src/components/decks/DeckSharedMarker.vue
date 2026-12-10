<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import { ArrowLeftRight } from '@lucide/vue'
import { contentionLabel, type DeckRowContention } from '@/lib/sharedCards'

// "Shared" on a card of the owner's deck whose copies another deck wants too, and there aren't
// enough for both (issue #762) — the copy has to move between decks, or one of them needs a
// proxy. The chip names the other decks and the shortfall (tooltip + accessible name) and
// opens the shared-cards page, which lists every such card.
//
// Owner's deck page only: the match comes off the caller's own all-decks read
// (`useDeckContention`), which a public or precon page has no business asking for. On a card
// tile it sits over art, so it takes the solid backing the tile's other chips use; in the
// compact list it is the plain tinted chip, icon-only on a phone, where the row's name column
// is already the narrowest thing on it (the accessible name carries the meaning either way).
const props = defineProps<{ game: string; contention: DeckRowContention; overlay?: boolean }>()

const label = computed(() => contentionLabel(props.contention))
</script>

<template>
  <RouterLink
    :to="`/decks/${game}/shared`"
    class="text-warning border-warning/40 inline-flex shrink-0 items-center gap-0.5 rounded-md border px-1.5 py-0.5 text-xs font-medium select-none hover:underline"
    :class="overlay ? 'bg-background/90 shadow' : 'bg-warning/15'"
    :aria-label="label"
    :title="label"
    data-testid="deck-shared-marker"
  >
    <ArrowLeftRight class="size-3" aria-hidden="true" /><span
      :class="overlay ? undefined : 'hidden sm:inline'"
      >Shared</span
    >
  </RouterLink>
</template>
