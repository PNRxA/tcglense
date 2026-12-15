<script setup lang="ts">
import { ChevronDown } from '@lucide/vue'
import DraftDeckOutline from '@/components/draft/DraftDeckOutline.vue'
import type { DraftBotSeat } from '@/lib/api'

// What the bots drafted, revealed once the draft is over (the server sends nothing of it
// before). One collapsible per bot, closed by default: it's the table's post-mortem, read on
// demand, and eight open pools would bury the save and play panels.
defineProps<{ bots: DraftBotSeat[] }>()
</script>

<template>
  <section aria-labelledby="draft-bots-heading">
    <h2 id="draft-bots-heading" class="mb-2 text-sm font-medium">What the bots drafted</h2>
    <div class="space-y-2">
      <details v-for="bot in bots" :key="bot.seat" class="bg-card group rounded-xl border">
        <summary
          class="focus-visible:ring-ring/50 flex cursor-pointer list-none items-center gap-2 rounded-xl p-3 text-sm outline-none focus-visible:ring-2 [&::-webkit-details-marker]:hidden"
        >
          <ChevronDown
            class="size-4 shrink-0 transition-transform group-open:rotate-180"
            aria-hidden="true"
          />
          <span class="font-medium">{{ bot.name }}</span>
          <span class="text-muted-foreground"
            >· seat {{ bot.seat }} · {{ bot.pick_count }} picks</span
          >
          <span
            v-if="bot.deck?.colors.length"
            class="text-muted-foreground ml-auto font-mono text-xs"
          >
            {{ bot.deck.colors.join('') }}
          </span>
        </summary>
        <div class="border-t p-3">
          <DraftDeckOutline v-if="bot.picks" :picks="bot.picks" :deck="bot.deck" />
          <p v-else class="text-muted-foreground text-sm">Hidden until the draft is over.</p>
        </div>
      </details>
    </div>
  </section>
</template>
