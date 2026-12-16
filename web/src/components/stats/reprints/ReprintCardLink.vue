<script setup lang="ts">
import { computed } from 'vue'
import { useDetailModalLink } from '@/composables/useDetailModalLink'

// A link to one card printing on the reprint watch: a real href to the card page (new tabs,
// crawlers), while a plain left-click opens the shared card modal over this page — the grids'
// and movers' idiom, through the one `useDetailModalLink` seam.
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
