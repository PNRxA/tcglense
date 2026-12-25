<script setup lang="ts">
import { computed } from 'vue'
import GrowthSparkline from '@/components/commanderStats/GrowthSparkline.vue'
import IdentityPips from '@/components/commanderStats/IdentityPips.vue'
import type { CommanderIdentity } from '@/lib/api'
import {
  bannedNote,
  groupByColours,
  identityKey,
  identityName,
  shareOf,
} from '@/lib/commanderStats'

// The 32 colour identities and how many commanders each has: grouped by colour count, one row
// per identity — its pips and name, the count, a bar against the largest identity and a
// sparkline of its growth over the years. Every row is a toggle for `v-model:selected` (an
// identity key, or null): picking one points the growth chart and the popular list at it, and
// picking it again clears the pick. An identity with no commanders still lists (as a zero) —
// the 32 are a fixed vocabulary, and a gap is a finding.
const props = defineProps<{ identities: CommanderIdentity[]; maxCount: number }>()
const selected = defineModel<string | null>('selected', { default: null })

const groups = computed(() => groupByColours(props.identities))

function toggle(row: CommanderIdentity) {
  const key = identityKey(row.identity)
  selected.value = selected.value === key ? null : key
}
</script>

<template>
  <!-- Columns, not a grid: the groups run 6, 10, 10 and 6 rows, which balance down two. -->
  <div class="gap-x-8 md:columns-2">
    <section v-for="group in groups" :key="group.label" class="mb-5 break-inside-avoid">
      <h3 class="text-muted-foreground mb-1.5 text-xs font-medium tracking-wide uppercase">
        {{ group.label }}
      </h3>
      <ul class="space-y-0.5">
        <li v-for="row in group.rows" :key="identityKey(row.identity)">
          <button
            type="button"
            class="hover:bg-accent/50 focus-visible:ring-ring/50 grid w-full grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 rounded-md px-2 py-1.5 text-left text-sm transition-colors focus-visible:ring-2 focus-visible:outline-none"
            :class="selected === identityKey(row.identity) ? 'bg-accent' : ''"
            :aria-pressed="selected === identityKey(row.identity)"
            :data-testid="`identity-${identityKey(row.identity)}`"
            @click="toggle(row)"
          >
            <span class="flex min-w-0 items-center gap-2">
              <IdentityPips :identity="row.identity" class="text-xs" />
              <span class="truncate font-medium">{{ identityName(row.identity) }}</span>
            </span>
            <span class="flex items-center gap-2">
              <GrowthSparkline v-if="row.count > 0" :counts="row.by_year" class="hidden xl:block" />
              <span
                class="min-w-8 text-right font-semibold tabular-nums"
                :class="row.count === 0 ? 'text-muted-foreground' : ''"
              >
                {{ row.count.toLocaleString('en-US') }}
              </span>
            </span>
            <span class="bg-muted col-span-2 block h-1.5 overflow-hidden rounded-full">
              <span
                class="bg-chart-1 block h-full rounded-full"
                :style="{ width: shareOf(row.count, maxCount) }"
              />
            </span>
            <span
              v-if="row.banned > 0"
              class="text-muted-foreground col-span-2 text-xs"
              :title="bannedNote(row.banned)"
            >
              +{{ row.banned }} banned
            </span>
          </button>
        </li>
      </ul>
    </section>
  </div>
</template>
