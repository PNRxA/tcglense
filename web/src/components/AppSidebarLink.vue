<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink, useRouter } from 'vue-router'
import ToolStageChip from '@/components/tools/ToolStageChip.vue'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import type { AriaCurrent } from '@/composables/useNav'
import type { NavLink } from '@/lib/nav'
import { prefetchRouteChunks } from '@/lib/prefetch'

// One row of the sidebar: icon + label, or in the md..lg rail the icon alone, where the label
// stays the link's accessible name and shows as a tooltip.
const props = defineProps<{
  link: NavLink
  current: AriaCurrent
  /** The game the row belongs to, given only when several share the rail — its icons repeat per
   * game there, so the tooltip has to tell them apart. */
  gameName?: string
  /** Its label always shows, so it needs no tooltip. */
  labelled?: boolean
}>()

const tooltip = computed(() =>
  props.gameName ? `${props.link.label} · ${props.gameName}` : props.link.label,
)

// Warm the target's JS chunk on hover/focus so the click lands on a loaded view (see
// lib/prefetch.ts — chunks only, never data/images).
const router = useRouter()
const warm = () => prefetchRouteChunks(router, props.link.to)
</script>

<template>
  <Tooltip :disabled="labelled">
    <TooltipTrigger as-child>
      <!-- `kind: 'index'` is the "…and the rest" row: muted, so it reads as a footnote to the
           rows above it — but only while it isn't current, whose treatment sets its own text
           colour. -->
      <RouterLink
        :to="link.to"
        :aria-current="current"
        class="hover:bg-sidebar-accent/60 aria-[current]:bg-sidebar-accent aria-[current]:text-sidebar-accent-foreground focus-visible:ring-sidebar-ring flex h-9 items-center justify-center gap-2.5 rounded-md text-sm transition-colors focus-visible:ring-2 focus-visible:outline-none focus-visible:ring-inset aria-[current]:font-medium labelled:justify-start labelled:px-2.5"
        :class="link.kind === 'index' ? '[&:not([aria-current])]:text-muted-foreground' : undefined"
        @pointerenter="warm"
        @focusin="warm"
      >
        <component
          :is="link.icon"
          v-if="link.icon"
          class="size-4 shrink-0"
          :class="current ? 'text-primary' : 'text-muted-foreground'"
          aria-hidden="true"
        />
        <span class="sr-only min-w-0 labelled:not-sr-only labelled:truncate">{{ link.label }}</span>
        <span v-if="link.stage" class="ml-auto hidden labelled:block">
          <ToolStageChip :stage="link.stage" />
        </span>
      </RouterLink>
    </TooltipTrigger>
    <TooltipContent side="right" :side-offset="6" class="lg:hidden">{{ tooltip }}</TooltipContent>
  </Tooltip>
</template>
