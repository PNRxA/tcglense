<script setup lang="ts">
import { computed } from 'vue'
import CardModalLink from '@/components/cards/CardModalLink.vue'
import IdentityPips from '@/components/commanderStats/IdentityPips.vue'
import type { CommanderIdentity, RankedCommander } from '@/lib/api'
import { identityName, rankLabel } from '@/lib/commanderStats'
import { plural } from '@/lib/plural'

// The most popular commanders — honest about what "popular" means. The rank is EDHREC's
// **global** popularity (how often a card is played across every Commander deck), the same
// figure and wording as the deck suggestions panel, printed under the list, always. With an
// identity picked: its top few by that rank. With none: each identity's single most popular
// commander, best rank first. When the server has no ranks loaded at all it says so, rather
// than an empty list that would read as "nobody plays these".
const props = defineProps<{
  game: string
  rankedAvailable: boolean
  selected: CommanderIdentity | null
  topPerIdentity: { identity: string[]; commander: RankedCommander }[]
}>()

const rows = computed(() => {
  const picked = props.selected
  if (!picked) return props.topPerIdentity
  return picked.popular.map((commander) => ({ identity: picked.identity, commander }))
})
const heading = computed(() =>
  props.selected
    ? `Most popular ${identityName(props.selected.identity)} commanders`
    : 'Most popular commander in each identity',
)
</script>

<template>
  <section class="bg-card rounded-xl border p-4 shadow-sm" data-testid="popular-commanders">
    <h2 class="text-base font-semibold">{{ heading }}</h2>
    <p v-if="!rankedAvailable" class="text-muted-foreground mt-3 text-sm">
      EDHREC popularity ranks aren't loaded on this server, so there's no ranking to show.
    </p>
    <template v-else>
      <ol v-if="rows.length" class="mt-3 divide-y">
        <li
          v-for="row in rows"
          :key="row.commander.card_id"
          class="flex items-center gap-3 py-1.5 text-sm"
        >
          <span class="text-muted-foreground w-14 shrink-0 text-xs tabular-nums">
            {{ rankLabel(row.commander.edhrec_rank) }}
          </span>
          <CardModalLink
            :game="game"
            :id="row.commander.card_id"
            class="min-w-0 flex-1 truncate font-medium hover:underline"
          >
            {{ row.commander.name }}
          </CardModalLink>
          <IdentityPips :identity="row.identity" class="text-xs" />
        </li>
      </ol>
      <p v-else class="text-muted-foreground mt-3 text-sm">
        No ranked commanders{{ selected ? ` in ${identityName(selected.identity)}` : '' }}.
      </p>
      <p v-if="selected && selected.unranked > 0" class="text-muted-foreground mt-2 text-xs">
        {{ plural(selected.unranked, 'commander') }} here carry no rank and aren't listed.
      </p>
      <p class="text-muted-foreground mt-3 text-xs">
        Ranked by EDHREC's global popularity — how often a card is played across every Commander
        deck — not by how strong or synergistic it is.
      </p>
    </template>
  </section>
</template>
