<script setup lang="ts">
import { computed } from 'vue'
import { ArrowLeft, ArrowRight, Bot } from '@lucide/vue'
import type { DraftSessionView } from '@/lib/api'
import { draftProgressLabel } from '@/lib/draft'

// Where the draft stands: the product, "Pack R of N · pick P", which way packs are passing, and
// the bots with how many cards each has taken — never what they took (the server doesn't send
// it until the draft is over).
const props = defineProps<{ view: DraftSessionView }>()

const progress = computed(() => draftProgressLabel(props.view))
const drafting = computed(() => props.view.status !== 'complete')
const left = computed(() => props.view.passing === 'left')
</script>

<template>
  <header class="bg-card rounded-xl border p-4">
    <div class="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
      <h1 class="min-w-0 text-xl font-semibold tracking-tight">
        <span class="break-words">{{ view.product_name }}</span>
        <span class="text-muted-foreground font-normal"> draft</span>
      </h1>
      <p class="text-sm font-medium tabular-nums" data-testid="draft-progress">{{ progress }}</p>
    </div>
    <p class="text-muted-foreground mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
      <span
        >{{ view.players }} players · {{ view.packs_per_player }}
        {{ view.packs_per_player === 1 ? 'pack' : 'packs' }} each</span
      >
      <span v-if="drafting" class="inline-flex items-center gap-1">
        <ArrowLeft v-if="left" class="size-3.5" aria-hidden="true" />
        Passing {{ view.passing }}
        <ArrowRight v-if="!left" class="size-3.5" aria-hidden="true" />
      </span>
    </p>
    <ul class="mt-3 flex flex-wrap gap-1.5" aria-label="The bots at the table">
      <li
        v-for="bot in view.bots"
        :key="bot.seat"
        class="bg-muted text-muted-foreground inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-xs"
      >
        <Bot class="size-3" aria-hidden="true" />
        <span class="text-foreground font-medium">{{ bot.name }}</span>
        <span class="tabular-nums">· {{ bot.pick_count }} picked</span>
      </li>
    </ul>
  </header>
</template>
