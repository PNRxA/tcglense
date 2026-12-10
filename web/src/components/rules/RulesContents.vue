<script setup lang="ts">
import { RouterLink } from 'vue-router'
import type { RulesSection } from '@/lib/api'
import { rulePath } from '@/lib/rules'

// The table of contents: the nine sections, each linking to its own page and listing its
// three-digit rules. A `nav` landmark — it is the document's navigation, the way a printed
// rulebook's contents page is.
defineProps<{ sections: RulesSection[]; game: string }>()
</script>

<template>
  <nav aria-label="Rules contents" class="grid gap-x-10 gap-y-8 md:grid-cols-2">
    <section v-for="section in sections" :key="section.number" class="min-w-0">
      <h2 class="text-lg font-semibold">
        <RouterLink :to="rulePath(game, section.number)" class="hover:text-primary">
          <span class="text-muted-foreground mr-1.5 tabular-nums">{{ section.number }}.</span>
          {{ section.text }}
        </RouterLink>
      </h2>
      <ol class="mt-2 space-y-0.5 border-l pl-3">
        <li v-for="rule in section.rules" :key="rule.number">
          <RouterLink
            :to="rulePath(game, rule.number)"
            class="hover:bg-accent hover:text-accent-foreground -mx-2 flex gap-2 rounded px-2 py-1 text-sm transition-colors"
          >
            <span class="text-muted-foreground font-mono tabular-nums">{{ rule.number }}</span>
            <span class="min-w-0">{{ rule.text }}</span>
          </RouterLink>
        </li>
      </ol>
    </section>
  </nav>
</template>
