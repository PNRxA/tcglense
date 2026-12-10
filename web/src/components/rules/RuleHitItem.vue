<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import RuleExamples from '@/components/rules/RuleExamples.vue'
import RuleText from '@/components/rules/RuleText.vue'
import type { RuleHit } from '@/lib/api'
import { ruleLabel, rulePath } from '@/lib/rules'

// One search hit on the rules contents page. A numbered entry leads with its number (the
// link to its page) and the headings it sits under, for context; a glossary term — which has
// no page of its own — is labelled "Glossary" with its term as the title. Examples stay
// folded: a hit is a pointer, and the rule's own page shows them in full.
const props = defineProps<{ hit: RuleHit; game: string }>()

const context = computed(() =>
  props.hit.ancestors.map((ancestor) => ruleLabel(ancestor, 40)).join(' › '),
)
const examplesLabel = computed(() =>
  props.hit.examples.length === 1 ? '1 example' : `${props.hit.examples.length} examples`,
)
</script>

<template>
  <article class="bg-card rounded-xl border p-4 shadow-sm">
    <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
      <RouterLink
        v-if="hit.number"
        :to="rulePath(game, hit.number)"
        class="bg-primary/10 text-primary hover:bg-primary/15 rounded px-2 py-0.5 font-mono text-sm font-semibold tabular-nums transition-colors"
        :aria-label="`Rule ${hit.number}`"
      >
        {{ hit.number }}
      </RouterLink>
      <span v-else class="bg-info/15 text-info rounded px-2 py-0.5 text-xs font-medium">
        Glossary
      </span>
      <p v-if="context" class="text-muted-foreground min-w-0 text-xs text-pretty">
        {{ context }}
      </p>
    </div>
    <h3 v-if="hit.term" class="mt-2 font-semibold">{{ hit.term }}</h3>
    <p
      class="mt-2 leading-relaxed text-pretty whitespace-pre-line"
      :class="hit.heading ? 'font-semibold' : ''"
    >
      <RuleText :text="hit.text" :game="game" />
    </p>
    <p v-if="hit.heading && hit.child_count" class="text-muted-foreground mt-1 text-sm">
      {{ hit.child_count }} {{ hit.child_count === 1 ? 'subrule' : 'subrules' }}
    </p>
    <details v-if="hit.examples.length" class="group mt-2">
      <summary
        class="text-muted-foreground hover:text-foreground w-fit cursor-pointer text-sm transition-colors"
      >
        {{ examplesLabel }}
      </summary>
      <RuleExamples :examples="hit.examples" :game="game" />
    </details>
  </article>
</template>
