<script setup lang="ts">
import CardModalLink from '@/components/cards/CardModalLink.vue'
import IdentityPips from '@/components/commanderStats/IdentityPips.vue'
import type { GameChangerList } from '@/lib/api'
import { plural } from '@/lib/commanderStats'

// Wizards' Game Changers list as the catalog flags it: every card on it, by name, with its
// colour identity, and a chip on the ones that can themselves lead a Commander deck (the same
// rule the counts above use). When the catalog carries no flag at all, it says the list isn't
// loaded rather than showing an empty list that would read as "there are none".
defineProps<{ game: string; list: GameChangerList }>()
</script>

<template>
  <section class="bg-card rounded-xl border p-4 shadow-sm" data-testid="game-changers">
    <h2 class="text-base font-semibold">Game Changers</h2>
    <p v-if="!list.available" class="text-muted-foreground mt-3 text-sm">
      The Game Changers list isn't loaded on this server.
    </p>
    <template v-else>
      <p class="text-muted-foreground mt-0.5 text-xs">
        {{ plural(list.total, 'card') }} on Wizards' list — cards that push a Commander deck up the
        brackets.
        <template v-if="list.cards.length < list.total">
          Showing the first {{ list.cards.length }} by name.
        </template>
      </p>
      <ul v-if="list.cards.length" class="mt-3 grid gap-x-6 sm:grid-cols-2 lg:grid-cols-3">
        <li
          v-for="card in list.cards"
          :key="card.card_id"
          class="flex min-w-0 items-center gap-2 border-b py-1.5 text-sm"
        >
          <CardModalLink
            :game="game"
            :id="card.card_id"
            class="min-w-0 flex-1 truncate hover:underline"
          >
            {{ card.name }}
          </CardModalLink>
          <span
            v-if="card.can_lead"
            class="bg-info/15 text-info shrink-0 rounded px-1.5 py-0.5 text-[0.65rem] font-medium"
          >
            Commander
          </span>
          <IdentityPips :identity="card.identity" class="text-xs" />
        </li>
      </ul>
      <p v-else class="text-muted-foreground mt-3 text-sm">No card is flagged as a Game Changer.</p>
    </template>
  </section>
</template>
