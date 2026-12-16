<script setup lang="ts">
import { computed } from 'vue'
import type { PreconCatalogStats } from '@/lib/api'
import { summaryFacts } from '@/lib/preconStats'

// The summary strip over the catalog: how many decks, the years they span (undated decks said
// apart, never folded into a year), how many deck types, and how many decks the MSRP comparison
// reaches — the last one up front because the value section's coverage is thin.
const props = defineProps<{ stats: PreconCatalogStats }>()
const facts = computed(() => summaryFacts(props.stats))
const count = (n: number) => n.toLocaleString()
</script>

<template>
  <dl class="grid grid-cols-2 gap-3 lg:grid-cols-4">
    <div class="bg-card rounded-xl border p-4 shadow-sm">
      <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">Decks</dt>
      <dd class="mt-1 text-2xl font-semibold tracking-tight tabular-nums">
        {{ count(facts.decks) }}
      </dd>
    </div>
    <div class="bg-card rounded-xl border p-4 shadow-sm">
      <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">Released</dt>
      <dd class="mt-1">
        <p class="text-2xl font-semibold tracking-tight tabular-nums">{{ facts.years ?? '—' }}</p>
        <p class="text-muted-foreground mt-0.5 text-xs tabular-nums">
          <template v-if="facts.yearCount">
            {{ count(facts.yearCount) }} {{ facts.yearCount === 1 ? 'year' : 'years' }} with decks
          </template>
          <template v-if="facts.undated">
            <template v-if="facts.yearCount"> · </template>{{ count(facts.undated) }} undated
          </template>
        </p>
      </dd>
    </div>
    <div class="bg-card rounded-xl border p-4 shadow-sm">
      <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">Deck types</dt>
      <dd class="mt-1 text-2xl font-semibold tracking-tight tabular-nums">
        {{ count(facts.types) }}
      </dd>
    </div>
    <div class="bg-card rounded-xl border p-4 shadow-sm">
      <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
        Compared to MSRP
      </dt>
      <dd class="mt-1">
        <p class="text-2xl font-semibold tracking-tight tabular-nums">
          {{ count(facts.compared) }}
          <span class="text-muted-foreground text-sm font-medium">of {{ count(facts.decks) }}</span>
        </p>
        <p class="text-muted-foreground mt-0.5 text-xs">decks with a known MSRP and value</p>
      </dd>
    </div>
  </dl>
</template>
