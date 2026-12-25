<script setup lang="ts">
import { computed } from 'vue'
import CardModalLink from '@/components/cards/CardModalLink.vue'
import IdentityPips from '@/components/commanderStats/IdentityPips.vue'
import type { CommanderComboStats } from '@/lib/api'
import {
  bracketTagLabel,
  groupByColours,
  identityKey,
  identityName,
  shareOf,
} from '@/lib/commanderStats'
import { plural } from '@/lib/plural'

// The Commander Spellbook combo database's shape: how many combos each colour identity holds,
// how upstream tags them by bracket, and the cards that are pieces of the most combos.
// Spellbook's data, credited and linked as its terms ask. **Unavailable is not zero**: a
// server that hasn't synced the dataset (`available: false`) gets a sentence saying so, never
// 32 zero bars that would read as "this game has no combos".
const props = defineProps<{ game: string; combos: CommanderComboStats }>()

const groups = computed(() => groupByColours(props.combos.by_identity))
const maxIdentity = computed(() => Math.max(0, ...props.combos.by_identity.map((r) => r.count)))
const maxBracket = computed(() => Math.max(0, ...props.combos.by_bracket.map((r) => r.count)))
</script>

<template>
  <section class="bg-card rounded-xl border p-4 shadow-sm" data-testid="combo-landscape">
    <div class="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
      <h2 class="text-base font-semibold">Combos</h2>
      <a
        :href="combos.source_url"
        target="_blank"
        rel="noopener noreferrer"
        class="text-muted-foreground text-xs hover:underline"
      >
        Data: {{ combos.source }}
      </a>
    </div>
    <p v-if="!combos.available" class="text-muted-foreground mt-3 text-sm">
      Combo data isn't loaded on this server, so there's nothing to count — that's not the same as
      there being no combos.
    </p>
    <template v-else>
      <p class="text-muted-foreground mt-0.5 text-xs">
        {{ plural(combos.total, 'combo') }} ·
        {{ combos.commander_legal.toLocaleString('en-US') }} with every piece legal in Commander
      </p>
      <div class="mt-4 grid grid-cols-1 gap-6 xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <div>
          <h3 class="text-sm font-medium">By colour identity</h3>
          <div class="mt-2 space-y-3">
            <div v-for="group in groups" :key="group.label">
              <p
                class="text-muted-foreground mb-1 text-[0.7rem] font-medium tracking-wide uppercase"
              >
                {{ group.label }}
              </p>
              <ul class="grid grid-cols-2 gap-x-4 gap-y-1 sm:grid-cols-3">
                <li
                  v-for="row in group.rows"
                  :key="identityKey(row.identity)"
                  class="min-w-0 text-xs"
                  :title="`${identityName(row.identity)}: ${plural(row.count, 'combo')}`"
                >
                  <span class="flex items-center justify-between gap-2">
                    <span class="flex min-w-0 items-center gap-1.5">
                      <IdentityPips :identity="row.identity" />
                      <span class="truncate">{{ identityName(row.identity) }}</span>
                    </span>
                    <span
                      class="tabular-nums"
                      :class="row.count === 0 ? 'text-muted-foreground' : 'font-medium'"
                    >
                      {{ row.count.toLocaleString('en-US') }}
                    </span>
                  </span>
                  <span class="bg-muted mt-0.5 block h-1 overflow-hidden rounded-full">
                    <span
                      class="bg-chart-2 block h-full rounded-full"
                      :style="{ width: shareOf(row.count, maxIdentity) }"
                    />
                  </span>
                </li>
              </ul>
            </div>
          </div>
        </div>
        <div class="space-y-6">
          <div>
            <h3 class="text-sm font-medium">By bracket tag</h3>
            <ul class="mt-2 space-y-1.5">
              <li v-for="row in combos.by_bracket" :key="row.tag ?? '—'" class="text-xs">
                <span class="flex justify-between gap-2">
                  <span>{{ bracketTagLabel(row.tag) }}</span>
                  <span class="font-medium tabular-nums">{{
                    row.count.toLocaleString('en-US')
                  }}</span>
                </span>
                <span class="bg-muted mt-0.5 block h-1 overflow-hidden rounded-full">
                  <span
                    class="bg-chart-2 block h-full rounded-full"
                    :style="{ width: shareOf(row.count, maxBracket) }"
                  />
                </span>
              </li>
            </ul>
            <p class="text-muted-foreground mt-2 text-xs">
              Commander Spellbook's own tag for how a combo plays, not a deck's bracket.
            </p>
          </div>
          <div>
            <h3 class="text-sm font-medium">In the most combos</h3>
            <ol class="mt-2 divide-y" data-testid="combo-top-cards">
              <li
                v-for="(card, i) in combos.top_cards"
                :key="card.oracle_id"
                class="flex items-center gap-2 py-1 text-sm"
              >
                <span class="text-muted-foreground w-5 shrink-0 text-xs tabular-nums">
                  {{ i + 1 }}
                </span>
                <CardModalLink
                  v-if="card.card_id"
                  :game="game"
                  :id="card.card_id"
                  class="min-w-0 flex-1 truncate hover:underline"
                >
                  {{ card.name }}
                </CardModalLink>
                <span v-else class="min-w-0 flex-1 truncate">{{ card.name }}</span>
                <span class="text-muted-foreground shrink-0 text-xs tabular-nums">
                  {{ plural(card.combos, 'combo') }}
                </span>
              </li>
            </ol>
          </div>
        </div>
      </div>
    </template>
  </section>
</template>
