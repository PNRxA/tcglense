<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import { ChevronRight } from '@lucide/vue'
import RuleExamples from '@/components/rules/RuleExamples.vue'
import RuleText from '@/components/rules/RuleText.vue'
import type { RuleEntry } from '@/lib/api'
import { rulePath } from '@/lib/rules'

// One numbered entry in a rule page's list of children: its number (a link to its own page,
// and the element's id so `#702.19b` lands on it), its text — a heading's title set as a
// title — and its examples. `expandable` marks a child whose own children the lookup left
// out (`descendants_omitted`), with a link that opens it to read them.
const props = defineProps<{ entry: RuleEntry; game: string; expandable?: boolean }>()

const subrules = computed(() =>
  props.entry.child_count === 1 ? '1 subrule' : `${props.entry.child_count} subrules`,
)
</script>

<template>
  <div :id="entry.number" class="scroll-mt-20">
    <p
      class="leading-relaxed text-pretty whitespace-pre-line"
      :class="entry.heading ? 'text-foreground font-semibold' : ''"
    >
      <RouterLink
        :to="rulePath(game, entry.number)"
        class="text-primary mr-1.5 font-mono text-sm font-semibold tabular-nums underline-offset-2 hover:underline"
        >{{ entry.number }}</RouterLink
      >
      <RuleText :text="entry.text" :game="game" />
      <!-- A titled child (`702.2 Deathtouch`) keeps its way in on the title's own line, so
        a long run of them (rule 702's ~200 keywords) reads as a compact index. -->
      <RouterLink
        v-if="expandable && entry.heading && entry.child_count > 0"
        :to="rulePath(game, entry.number)"
        class="text-muted-foreground hover:text-foreground ml-2 inline-flex items-center gap-0.5 align-baseline text-sm font-normal whitespace-nowrap transition-colors"
      >
        {{ subrules }}
        <span class="sr-only">of rule {{ entry.number }}</span>
        <ChevronRight class="size-3.5 self-center" aria-hidden="true" />
      </RouterLink>
    </p>
    <RuleExamples :examples="entry.examples" :game="game" />
    <RouterLink
      v-if="expandable && !entry.heading && entry.child_count > 0"
      :to="rulePath(game, entry.number)"
      class="text-muted-foreground hover:text-foreground mt-1 inline-flex items-center gap-0.5 text-sm transition-colors"
    >
      Read its {{ subrules }}
      <span class="sr-only">of rule {{ entry.number }}</span>
      <ChevronRight class="size-3.5" aria-hidden="true" />
    </RouterLink>
  </div>
</template>
