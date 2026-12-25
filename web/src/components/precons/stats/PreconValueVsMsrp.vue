<script setup lang="ts">
import { computed } from 'vue'
import { ArrowDown, ArrowUp, Info } from '@lucide/vue'
import PreconValueRowItem from '@/components/precons/stats/PreconValueRowItem.vue'
import type { PreconValueStats } from '@/lib/api'
import { coverageBuckets, coverageLine, ratioText } from '@/lib/preconStats'

// Estimated value against MSRP. The comparison's reach is said first and in full — how many
// decks could be compared and, bucket by bucket, why the rest couldn't — because MSRPs are
// curated for few products and an unknown must never read as a zero. The value is worded as an
// estimate (the deck proper's singles at today's prices, a floor when some are unpriced), never
// as what the sealed product sells for. A product several decks share is its own unknown bucket,
// and the remaining caveat (the linked product may be a premium SKU) is said. Above/below take
// the status tokens plus an arrow.
const props = defineProps<{ game: string; value: PreconValueStats; deckCount: number }>()

const coverage = computed(() => coverageLine(props.value, props.deckCount))
const buckets = computed(() => coverageBuckets(props.value))
const count = (n: number) => n.toLocaleString()
</script>

<template>
  <section class="bg-card rounded-xl border p-4 shadow-sm" aria-labelledby="precon-value">
    <h2 id="precon-value" class="text-base font-semibold">Estimated value vs MSRP</h2>
    <p class="text-muted-foreground mt-0.5 flex gap-2 text-xs leading-relaxed">
      <Info class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
      <span>
        A deck's value is an estimate: its deck proper's singles at today's market prices — what the
        cards would fetch one by one, not what the sealed product sells for — and only a floor when
        some of its cards have no price. MSRPs are recorded by hand for a subset of products, so
        most decks can't be compared yet. A deck whose product ships several decks isn't compared
        (that MSRP is the whole product's), and a deck is compared against the first product listed
        for it, which can be a premium or collector's edition.
      </span>
    </p>

    <div class="bg-muted/40 mt-4 rounded-lg px-3 py-2.5 text-sm">
      <p class="font-medium">{{ coverage }}.</p>
      <ul class="text-muted-foreground mt-1 flex flex-wrap gap-x-4 gap-y-0.5 text-xs tabular-nums">
        <li v-for="bucket in buckets" :key="bucket.key">
          {{ count(bucket.count) }} {{ bucket.label }}
        </li>
      </ul>
    </div>

    <template v-if="value.compared > 0">
      <dl class="mt-4 grid grid-cols-2 gap-3 sm:grid-cols-4">
        <div>
          <dt class="text-muted-foreground text-xs">Above MSRP</dt>
          <dd class="text-success flex items-center gap-1 text-xl font-semibold tabular-nums">
            <ArrowUp class="size-4" aria-hidden="true" />{{ count(value.above_msrp) }}
          </dd>
        </div>
        <div>
          <dt class="text-muted-foreground text-xs">Below MSRP</dt>
          <dd class="text-destructive flex items-center gap-1 text-xl font-semibold tabular-nums">
            <ArrowDown class="size-4" aria-hidden="true" />{{ count(value.below_msrp) }}
          </dd>
        </div>
        <div>
          <dt class="text-muted-foreground text-xs">At MSRP</dt>
          <dd class="text-xl font-semibold tabular-nums">{{ count(value.at_msrp) }}</dd>
        </div>
        <div>
          <dt class="text-muted-foreground text-xs">Median value / MSRP</dt>
          <dd class="text-xl font-semibold tabular-nums">
            {{ value.median_ratio == null ? '—' : ratioText(value.median_ratio) }}
          </dd>
        </div>
      </dl>
      <div class="mt-4 grid grid-cols-1 gap-x-8 gap-y-4 md:grid-cols-2">
        <section aria-labelledby="precon-value-above">
          <h3 id="precon-value-above" class="text-sm font-semibold">Most above MSRP</h3>
          <ol v-if="value.top_above.length" class="divide-y">
            <li v-for="row in value.top_above" :key="row.precon.slug">
              <PreconValueRowItem :game="game" :row="row" />
            </li>
          </ol>
          <p v-else class="text-muted-foreground mt-2 text-sm">No compared deck is above MSRP.</p>
        </section>
        <section aria-labelledby="precon-value-below">
          <h3 id="precon-value-below" class="text-sm font-semibold">Most below MSRP</h3>
          <ol v-if="value.top_below.length" class="divide-y">
            <li v-for="row in value.top_below" :key="row.precon.slug">
              <PreconValueRowItem :game="game" :row="row" />
            </li>
          </ol>
          <p v-else class="text-muted-foreground mt-2 text-sm">No compared deck is below MSRP.</p>
        </section>
      </div>
    </template>
  </section>
</template>
