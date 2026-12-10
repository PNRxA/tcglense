<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import ManaSymbols from '@/components/cards/ManaSymbols.vue'
import { rulePath } from '@/lib/rules'
import { splitRuleRefs } from '@/lib/rulesText'

// Comprehensive Rules text with its cross-references ("See rule 702.19") as links to those
// rules' pages and its `{T}`-style symbols as mana icons. The root is an inline <span>, so
// the caller owns layout — a `whitespace-pre-line` parent keeps the CR's multi-paragraph
// `\n` breaks. Segments come from `lib/rulesText.ts`; nothing here is `v-html`.
const props = defineProps<{ text: string; game: string }>()

const segments = computed(() => splitRuleRefs(props.text))
</script>

<template>
  <span
    ><template v-for="(segment, index) in segments" :key="index"
      ><RouterLink
        v-if="segment.number"
        :to="rulePath(game, segment.number)"
        class="text-primary font-medium underline-offset-2 hover:underline"
        >{{ segment.text }}</RouterLink
      ><ManaSymbols v-else :text="segment.text" /></template
  ></span>
</template>
