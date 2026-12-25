<script setup lang="ts">
import { CircleCheck, Mic } from '@lucide/vue'
import { ASSISTANT_ADD_EXAMPLE } from '@/lib/assistantAdd'

// Mock of an AI assistant using the TCGLense MCP connector, for the signed-out Home.
// Decorative, with made-up values. The microphone marks the request as spoken, in the
// assistant's own app.
//
// The exchange follows what the server actually asks of an assistant (`api/src/mcp/`'s
// instructions and `add_cards`' description): show the exact cards — name, set, collector
// number, quantity, foil or not — and get the user's explicit yes before any change, add by
// delta, then report the counts the tool returned. Keep the mock to that script; it is the
// product's promise.

// The cards the assistant found for ASSISTANT_ADD_EXAMPLE and proposes to add.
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
  <div class="grid gap-3 text-xs md:grid-cols-2 md:gap-5">
    <!-- The ask, then the exact cards it found and the confirmation it asks for. -->
    <div class="space-y-3">
      <p
        class="bg-primary text-primary-foreground ml-auto flex w-fit max-w-[85%] gap-2 rounded-xl rounded-br-sm px-3 py-2"
      >
        <Mic class="mt-px size-3.5 shrink-0" />
        {{ ASSISTANT_ADD_EXAMPLE }}
      </p>
      <div class="bg-card rounded-xl rounded-bl-sm border px-3 py-2.5">
        <ul class="divide-y">
          <li
            v-for="card in proposed"
            :key="card.name"
            class="flex items-center justify-between gap-2 py-1.5 first:pt-0"
          >
            <span class="flex min-w-0 gap-2">
              <span class="truncate font-medium">{{ card.name }}</span>
              <span class="text-muted-foreground shrink-0 tabular-nums">
                {{ card.set }} · #{{ card.number }}
              </span>
            </span>
            <span class="flex shrink-0 items-center gap-1.5">
              <span v-if="card.foil" class="bg-foil/15 text-foil rounded-md px-1.5 font-medium">
                Foil
              </span>
              <span class="font-semibold tabular-nums">{{ card.qty }}</span>
            </span>
          </li>
        </ul>
        <p class="border-t pt-2">Add these to your collection?</p>
      </div>
    </div>
    <!-- The explicit yes, then the counts the tool reported back; a phone stops at the question. -->
    <div class="hidden space-y-3 md:block md:self-end">
      <p
        class="bg-primary text-primary-foreground ml-auto flex w-fit gap-2 rounded-xl rounded-br-sm px-3 py-2"
      >
        <Mic class="mt-px size-3.5 shrink-0" />
        Yes, add them.
      </p>
      <div class="bg-card rounded-xl rounded-bl-sm border px-3 py-2.5">
        <p class="flex items-center gap-1.5 font-medium">
          <CircleCheck class="text-success size-3.5 shrink-0" />
          Added. You now have:
        </p>
        <ul class="text-muted-foreground mt-1.5 space-y-0.5">
          <li v-for="row in results" :key="row.name">
            <span class="text-foreground">{{ row.name }}</span> {{ row.count }}
          </li>
        </ul>
      </div>
    </div>
  </div>
</template>
