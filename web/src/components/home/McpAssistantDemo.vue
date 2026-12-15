<script setup lang="ts">
import { Bot, Cable, CircleCheck } from '@lucide/vue'

// Presentational-only mock of an AI assistant using the TCGLense MCP connector, for the
// homepage's decorative feature rows. Every value is illustrative and hard-coded — no props,
// no queries, nothing focusable; a sibling of LifeCounterDemo.vue and BoosterOddsDemo.vue.
//
// The exchange follows what the server actually asks of an assistant (`api/src/mcp/`'s
// instructions and `add_cards`' description): show the exact cards — name, set, collector
// number, quantity, foil or not — and get the user's explicit yes before any change, add by
// delta, then report the counts the tool returned. Keep the mock to that script; it is the
// product's promise.

// The cards the assistant found and proposes to add.
const proposed = [
  { name: 'Sol Ring', set: 'C21', number: '263', qty: '×2', foil: false },
  { name: 'Arcane Signet', set: 'CMR', number: '297', qty: '×1', foil: true },
]

// The resulting counts the add reported back.
const results = [
  { name: 'Sol Ring', count: '3 regular' },
  { name: 'Arcane Signet', count: '1 foil' },
]
</script>

<template>
  <!-- Decorative mock UI — illustrative values, not real market data. -->
  <div class="flex items-center justify-between gap-2">
    <span class="flex min-w-0 items-center gap-1.5 text-sm font-semibold">
      <Bot class="size-4 shrink-0" aria-hidden="true" />
      <span class="truncate">Your assistant</span>
    </span>
    <span
      class="border-primary/30 bg-primary/10 text-primary inline-flex shrink-0 items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-medium"
    >
      <Cable class="size-3" aria-hidden="true" />
      TCGLense via MCP
    </span>
  </div>

  <div class="mt-4 space-y-2.5 text-xs">
    <!-- You: the ask. -->
    <div class="flex justify-end">
      <p class="bg-primary text-primary-foreground max-w-[85%] rounded-2xl rounded-br-sm px-3 py-2">
        Add two Sol Rings and a foil Arcane Signet to my collection.
      </p>
    </div>

    <!-- The assistant: the exact cards it found, then the confirmation it asks for. -->
    <div class="bg-muted/50 max-w-[92%] rounded-2xl rounded-bl-sm border px-3 py-2.5">
      <p>I found these printings:</p>
      <ul class="bg-background/60 mt-2 divide-y rounded-lg border">
        <li
          v-for="card in proposed"
          :key="card.name"
          class="flex items-center justify-between gap-2 px-2.5 py-1.5"
        >
          <span class="min-w-0">
            <span class="block truncate font-medium">{{ card.name }}</span>
            <span class="text-muted-foreground block text-[10px] tabular-nums">
              {{ card.set }} · #{{ card.number }}
            </span>
          </span>
          <span class="flex shrink-0 items-center gap-1.5">
            <span
              v-if="card.foil"
              class="bg-foil/15 text-foil rounded px-1.5 py-0.5 text-[10px] leading-none font-medium"
            >
              Foil
            </span>
            <span class="font-semibold tabular-nums">{{ card.qty }}</span>
          </span>
        </li>
      </ul>
      <p class="mt-2">Add these to your collection?</p>
    </div>

    <!-- You: the explicit yes. -->
    <div class="flex justify-end">
      <p class="bg-primary text-primary-foreground max-w-[85%] rounded-2xl rounded-br-sm px-3 py-2">
        Yes, add them.
      </p>
    </div>

    <!-- The assistant: the counts the tool reported back. -->
    <div class="bg-muted/50 max-w-[92%] rounded-2xl rounded-bl-sm border px-3 py-2.5">
      <p class="flex items-center gap-1.5 font-medium">
        <CircleCheck class="text-success size-3.5 shrink-0" aria-hidden="true" />
        Added. You now have:
      </p>
      <p class="text-muted-foreground mt-1">
        <template v-for="(row, index) in results" :key="row.name">
          <span v-if="index > 0"> · </span>
          <span class="text-foreground">{{ row.name }}</span>
          {{ row.count }}
        </template>
      </p>
    </div>
  </div>
</template>
