<script setup lang="ts">
import { Layers, Sparkles } from '@lucide/vue'

// A mock card for the signed-out Home's hero: name bar, art, type line, rules text, and the
// count badges the real grids wear (OwnedCountBadge's chip). `ghost` is one still missing.
// Purely decorative.
defineProps<{
  tint?: boolean
  ghost?: boolean
  layers?: number
  foil?: number
}>()

const badge =
  'bg-primary text-primary-foreground inline-flex items-center gap-0.5 rounded-md px-1.5 ' +
  'py-0.5 text-xs font-semibold shadow tabular-nums'
</script>

<template>
  <div class="relative">
    <div
      class="bg-card flex aspect-[5/7] flex-col gap-1.5 rounded-lg border p-1.5"
      :class="ghost ? 'border-dashed opacity-50' : 'shadow-card'"
    >
      <div class="bg-foreground/20 h-1.5 w-3/4 shrink-0 rounded-full"></div>
      <div
        class="flex-1 rounded-sm bg-gradient-to-br"
        :class="tint ? 'from-primary/45 to-primary/10' : 'from-foreground/20 to-foreground/5'"
      ></div>
      <div class="bg-foreground/15 h-1 w-1/2 shrink-0 rounded-full"></div>
      <div class="bg-foreground/10 h-1 shrink-0 rounded-full"></div>
      <div class="bg-foreground/10 mb-3 h-1 w-4/5 shrink-0 rounded-full"></div>
    </div>
    <div v-if="layers || foil" class="absolute bottom-1.5 left-1.5 flex items-center gap-1">
      <span v-if="layers" :class="badge">
        <Layers class="size-3" aria-hidden="true" />
        {{ layers }}
      </span>
      <span v-if="foil" :class="badge">
        <Sparkles class="size-3" aria-hidden="true" />
        {{ foil }}
      </span>
    </div>
  </div>
</template>
