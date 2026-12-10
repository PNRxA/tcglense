<script setup lang="ts">
import RuleText from '@/components/rules/RuleText.vue'

// A rule's "Example:" paragraphs, set off from the rule itself the way the printed CR does:
// a labelled, indented aside in a quieter voice. The API strips the "Example: " prefix, so
// the label is ours.
defineProps<{ examples: string[]; game: string }>()
</script>

<template>
  <ul v-if="examples.length" class="mt-3 space-y-2" aria-label="Examples">
    <li
      v-for="(example, index) in examples"
      :key="index"
      class="border-border text-muted-foreground border-l-2 pl-3 text-sm leading-relaxed text-pretty whitespace-pre-line"
    >
      <span class="text-foreground/80 font-medium">Example: </span>
      <RuleText :text="example" :game="game" />
    </li>
  </ul>
</template>
