<script setup lang="ts">
import { computed } from 'vue'
import IdentityPips from '@/components/commanderStats/IdentityPips.vue'
import type { CommanderCounts } from '@/lib/api'
import { identityName, totalByYear } from '@/lib/commanderStats'
import { plural } from '@/lib/plural'

// The landscape's headline tiles — how many commanders there are, how many arrived in the
// latest year, and the identity with the most — and, under them, exactly what was counted:
// the deck rules' "may lead a Commander deck", legal in Commander, once per card. The cards
// that rule lets lead but the format bans, doesn't allow, or carries no legality for are said
// out loud as their own counts, never silently folded in or dropped.
const props = defineProps<{ commanders: CommanderCounts }>()

const latest = computed(() => {
  const years = props.commanders.years
  if (!years.length) return null
  const perYear = totalByYear(props.commanders.identities, years.length)
  return { year: years[years.length - 1], count: perYear[perYear.length - 1] ?? 0 }
})
const largest = computed(() =>
  props.commanders.identities.reduce<(typeof props.commanders.identities)[number] | null>(
    (best, row) => (row.count > 0 && (!best || row.count > best.count) ? row : best),
    null,
  ),
)
const legalityMissing = computed(
  () => props.commanders.total === 0 && props.commanders.unknown_legality > 0,
)
const excluded = computed(() => {
  const c = props.commanders
  return [
    c.banned ? `${plural(c.banned, 'card')} banned in Commander` : null,
    c.not_legal
      ? `${c.not_legal.toLocaleString('en-US')} not legal in it (tokens, digital-only and joke cards)`
      : null,
    c.unknown_legality
      ? `${c.unknown_legality.toLocaleString('en-US')} with no legality data`
      : null,
  ].filter((part): part is string => part != null)
})
</script>

<template>
  <div class="space-y-3">
    <dl class="grid grid-cols-1 gap-3 sm:grid-cols-3">
      <div class="bg-card rounded-xl border p-4 shadow-sm">
        <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          Commanders
        </dt>
        <dd class="mt-1 text-2xl font-semibold tracking-tight tabular-nums">
          {{ commanders.total.toLocaleString('en-US') }}
        </dd>
      </div>
      <div class="bg-card rounded-xl border p-4 shadow-sm">
        <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          New in {{ latest?.year ?? '—' }}
        </dt>
        <dd class="mt-1 text-2xl font-semibold tracking-tight tabular-nums">
          {{ latest ? `+${latest.count.toLocaleString('en-US')}` : '—' }}
        </dd>
      </div>
      <div class="bg-card rounded-xl border p-4 shadow-sm">
        <dt class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
          Most commanders
        </dt>
        <dd v-if="largest" class="mt-1 flex items-center gap-2">
          <IdentityPips :identity="largest.identity" class="text-base" />
          <span class="truncate text-lg font-semibold">{{ identityName(largest.identity) }}</span>
          <span class="text-muted-foreground text-sm tabular-nums">
            {{ largest.count.toLocaleString('en-US') }}
          </span>
        </dd>
        <dd v-else class="text-muted-foreground mt-1 text-2xl font-semibold">—</dd>
      </div>
    </dl>
    <p v-if="legalityMissing" class="text-warning text-xs">
      This server has no Commander legality data loaded, so no card can be counted as a legal
      commander yet.
    </p>
    <p class="text-muted-foreground text-xs" data-testid="commander-counted">
      Counted once per card (every printing together): cards the deck rules let lead a Commander
      deck — a legendary creature or Vehicle, a Spacecraft that becomes a creature, a Background, or
      a card that says it can be your commander — that are legal in Commander, by the year of their
      first printing.
      <template v-if="excluded.length">Not counted: {{ excluded.join('; ') }}.</template>
    </p>
  </div>
</template>
