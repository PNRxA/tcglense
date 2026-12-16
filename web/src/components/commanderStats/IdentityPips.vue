<script setup lang="ts">
import { computed } from 'vue'
import ManaSymbols from '@/components/cards/ManaSymbols.vue'
import { identityLabel, identityPips } from '@/lib/commanderStats'

// A colour identity as mana pips (`{C}` for colourless) — the app's identity idiom
// (`DeckIdentity`) — framed as one image so a screen reader hears "Azorius (white, blue)"
// rather than a run of "… mana" fragments.
const props = defineProps<{ identity: readonly string[] }>()
const text = computed(() => identityPips(props.identity))
const label = computed(() => identityLabel(props.identity))
</script>

<template>
  <ManaSymbols :text="text" class="shrink-0 leading-none" role="img" :aria-label="label" />
</template>
