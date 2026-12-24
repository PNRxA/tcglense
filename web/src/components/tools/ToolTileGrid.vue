<script setup lang="ts">
import { ChevronRight } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import ToolStageChip from '@/components/tools/ToolStageChip.vue'
import { toolPath, type ToolEntry } from '@/lib/tools'

// One game's tools as tiles, straight from the `lib/tools.ts` registry. Shared by the all-games
// Tools page and a single game's.
defineProps<{ game: string; tools: readonly ToolEntry[] }>()
</script>

<template>
  <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-3">
    <RouterLink
      v-for="tool in tools"
      :key="tool.slug"
      :to="toolPath(game, tool.slug)"
      class="bg-card hover:border-ring/60 hover:bg-accent/40 group flex items-center gap-4 rounded-xl border p-5 transition-colors"
    >
      <div class="bg-muted flex size-12 shrink-0 items-center justify-center rounded-lg">
        <component :is="tool.icon" class="size-6" />
      </div>
      <div class="min-w-0 flex-1">
        <p class="flex items-center gap-2 font-medium">
          {{ tool.name }}
          <ToolStageChip v-if="tool.stage" :stage="tool.stage" />
        </p>
        <p class="text-muted-foreground mt-1 text-sm">{{ tool.blurb }}</p>
      </div>
      <ChevronRight
        class="text-muted-foreground size-5 shrink-0 transition-transform group-hover:translate-x-0.5"
      />
    </RouterLink>
  </div>
</template>
