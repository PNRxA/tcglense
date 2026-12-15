<script setup lang="ts">
import { computed, toRef } from 'vue'
import { TrendingDown, TrendingUp } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import SetIcon from '@/components/cards/SetIcon.vue'
import { useSetsQuery } from '@/composables/useCatalog'
import { useCurrency } from '@/composables/useCurrency'
import type { TrendSet } from '@/lib/api'
import { formatSignedMoney, formatSignedPct } from '@/lib/valueChange'

// One side of "Sets on the move": the sets whose summed singles value rose (or fell) the most
// by percent, each linking to its set page with its priced count and movement. The icon's
// presence comes from the game's cached set list (`['sets', game]`, the entry the set pages
// share) — the trends payload doesn't carry it — so a set without an icon shows the glyph
// rather than asking the icon route for a 404.
const props = defineProps<{ game: string; sets: readonly TrendSet[]; direction: 'up' | 'down' }>()

const money = useCurrency()
const setsQuery = useSetsQuery(toRef(props, 'game'))
const iconed = computed(
  () =>
    new Set((setsQuery.data.value?.data ?? []).filter((s) => s.icon_svg_uri).map((s) => s.code)),
)
const tone = computed(() => (props.direction === 'up' ? 'text-success' : 'text-destructive'))
const chip = computed(() =>
  props.direction === 'up' ? 'bg-success/15 text-success' : 'bg-destructive/15 text-destructive',
)
</script>

<template>
  <section class="min-w-0">
    <h3
      class="flex items-center gap-1.5 text-xs font-semibold tracking-wide uppercase"
      :class="tone"
    >
      <component
        :is="direction === 'up' ? TrendingUp : TrendingDown"
        class="size-3.5"
        aria-hidden="true"
      />
      {{ direction === 'up' ? 'Sets up' : 'Sets down' }}
    </h3>
    <ul v-if="sets.length" class="mt-2 space-y-1">
      <li v-for="set in sets" :key="set.code">
        <RouterLink
          :to="`/cards/${game}/sets/${set.code}`"
          class="group hover:bg-muted/50 -mx-2 flex items-center gap-3 rounded-md px-2 py-1.5"
        >
          <SetIcon :game="game" :code="set.code" :has-icon="iconed.has(set.code)" />
          <div class="min-w-0 flex-1">
            <p class="truncate text-sm font-medium group-hover:underline" :title="set.name">
              {{ set.name }}
            </p>
            <p class="text-muted-foreground text-xs tabular-nums">
              {{ set.code.toUpperCase() }} · {{ set.stats.priced.toLocaleString() }} priced
            </p>
          </div>
          <div class="shrink-0 text-right">
            <p class="text-sm font-semibold tabular-nums" :class="tone">
              {{ formatSignedMoney(set.stats.change_usd, money.formatUsd) }}
            </p>
            <span
              v-if="formatSignedPct(set.stats.change_pct)"
              class="mt-0.5 inline-block rounded-md px-1.5 py-0.5 text-[0.65rem] leading-none font-semibold tabular-nums"
              :class="chip"
            >
              {{ formatSignedPct(set.stats.change_pct) }}
            </span>
          </div>
        </RouterLink>
      </li>
    </ul>
    <p v-else class="text-muted-foreground mt-2 text-sm">
      {{ direction === 'up' ? 'No sets rose.' : 'No sets fell.' }}
    </p>
  </section>
</template>
