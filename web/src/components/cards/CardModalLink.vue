<script setup lang="ts">
import { computed } from 'vue'
import { useDetailModalLink } from '@/composables/useDetailModalLink'

// A link to one card printing that opens the shared card-detail modal over the current page:
// the real card page stays the href (new tabs, middle/modifier clicks, crawlers), while a plain
// left-click adds `?card=<id>` instead of navigating — the browse grids' idiom, through the one
// `useDetailModalLink` seam. The slot is the link's content; attributes (`class`, `title`,
// `aria-*`, `tabindex`) fall through to the `<a>`. Used by the stats pages, the set page's
// stats panel, the binder pockets and the league deck records' commanders.
const props = defineProps<{ game: string; id: string }>()
const link = useDetailModalLink()
const href = computed(() => link.hrefFor('card', props.game, props.id))
</script>

<template>
  <a
    :href="href"
    @click="link.onActivate($event, 'card', game, id)"
    @pointerenter="link.warm('card')"
    @focusin="link.warm('card')"
  >
    <slot />
  </a>
</template>
