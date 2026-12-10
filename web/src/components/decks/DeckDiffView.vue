<script setup lang="ts">
import { computed } from 'vue'
import { Button } from '@/components/ui/button'
import { useDetailModalLink } from '@/composables/useDetailModalLink'
import type { DeckDiff, DeckDiffChange, DeckDiffSection } from '@/lib/api'
import {
  DECK_DIFF_CHANGE_CLASS,
  DECK_DIFF_CHANGE_LABEL,
  countsLabel,
  deltaLabel,
  foilLabel,
  groupByChange,
} from '@/lib/deckDiff'

// The body of a deck diff (one `DeckDiff` response), shared by "Compare with another deck"
// (issue #674) and the History panel's "what changed since this snapshot" (issue #764). It
// owns only the layout: the two views of one response and the rows. The caller owns where the
// diff came from and the wording that names its two sides.
//
// * **Two layouts of one response.** "By section" lists each section (matched by name) with
//   its own added / removed / changed rows — a card moved between sections shows in both,
//   which is what happened there. "Whole deck" is the section-agnostic fold over the deck
//   proper, where such a move nets to nothing.
// * **Maybeboards** appear in the section view flagged, as the deck page shows them, and
//   never in the whole-deck view — a card under consideration isn't a change (issue #570).
const props = withDefaults(
  defineProps<{
    game: string
    diff: DeckDiff
    /** Per-kind headings that override the neutral `Added` / `Removed` … — a snapshot diff
     *  says *since this snapshot* so its direction can't be misread. */
    changeLabels?: Partial<Record<DeckDiffChange, string>>
    /** Shown when the two sides hold the same cards in the same counts. */
    emptyLabel?: string
    /** Shown in the whole-deck view when only the sections cards are filed under differ. */
    movedOnlyLabel?: string
  }>(),
  {
    changeLabels: () => ({}),
    emptyLabel: 'These two decks hold the same cards in the same counts.',
    movedOnlyLabel:
      "The two decks play the same cards — only which section they're filed under differs.",
  },
)

// The layout is the caller's (`v-model:layout`), so it survives this view unmounting while
// the next diff loads — picking another deck or snapshot keeps the owner's choice.
const layout = defineModel<'sections' | 'deck'>('layout', { default: 'sections' })

/** The whole-deck fold, shaped like a single section so both layouts share one renderer. */
const wholeDeck = computed<DeckDiffSection[]>(() =>
  props.diff.cards.length
    ? [
        {
          name: 'Whole deck',
          base_section_id: null,
          other_section_id: null,
          is_maybeboard: false,
          entries: props.diff.cards,
          unchanged: props.diff.summary.unchanged,
        },
      ]
    : [],
)
const sections = computed<DeckDiffSection[]>(() =>
  layout.value === 'deck' ? wholeDeck.value : props.diff.sections,
)

function heading(change: DeckDiffChange): string {
  return props.changeLabels[change] ?? DECK_DIFF_CHANGE_LABEL[change]
}

const { hrefFor, onActivate, warm } = useDetailModalLink()
</script>

<template>
  <div class="space-y-4">
    <div class="flex flex-wrap items-center gap-2">
      <Button
        size="sm"
        :variant="layout === 'sections' ? 'secondary' : 'ghost'"
        :aria-pressed="layout === 'sections'"
        @click="layout = 'sections'"
        >By section</Button
      >
      <Button
        size="sm"
        :variant="layout === 'deck' ? 'secondary' : 'ghost'"
        :aria-pressed="layout === 'deck'"
        @click="layout = 'deck'"
        >Whole deck</Button
      >
      <span class="text-muted-foreground ml-auto text-xs tabular-nums">
        {{ diff.base.total_cards }} → {{ diff.other.total_cards }} cards
      </span>
    </div>

    <p v-if="!sections.length" class="text-muted-foreground text-sm">
      <template v-if="layout === 'deck' && diff.sections.length">{{ movedOnlyLabel }}</template>
      <template v-else>{{ emptyLabel }}</template>
    </p>

    <section v-for="section in sections" :key="section.name" class="space-y-2">
      <div class="flex items-baseline justify-between gap-2 border-b pb-1">
        <h3 class="flex items-center gap-2 text-sm font-medium">
          {{ section.name }}
          <span
            v-if="section.is_maybeboard"
            class="text-muted-foreground rounded-md border px-1.5 py-0.5 text-xs font-medium"
            >Maybeboard</span
          >
        </h3>
        <span v-if="section.unchanged > 0" class="text-muted-foreground text-xs tabular-nums"
          >{{ section.unchanged }} unchanged</span
        >
      </div>
      <div v-for="group in groupByChange(section.entries)" :key="group.change">
        <h4 class="text-muted-foreground mb-1 text-xs font-medium uppercase tracking-wide">
          {{ heading(group.change) }}
        </h4>
        <ul class="divide-y">
          <li
            v-for="entry in group.entries"
            :key="entry.name"
            class="flex items-center gap-3 py-1 text-sm"
          >
            <!-- The delta chip carries the change's token; the row's text stays neutral,
              so a long list of removals doesn't read as one red block. -->
            <span
              class="inline-flex w-10 shrink-0 justify-center rounded-md px-1.5 py-0.5 text-xs font-medium tabular-nums"
              :class="DECK_DIFF_CHANGE_CLASS[entry.change]"
              :title="heading(entry.change)"
              >{{ deltaLabel(entry.delta) }}</span
            >
            <a
              :href="hrefFor('card', game, entry.card.id)"
              class="min-w-0 flex-1 truncate hover:underline"
              @click="onActivate($event, 'card', game, entry.card.id)"
              @pointerenter="warm('card')"
              @focusin="warm('card')"
              >{{ entry.name }}</a
            >
            <span class="text-muted-foreground shrink-0 text-xs tabular-nums">{{
              [countsLabel(entry), foilLabel(entry)].filter(Boolean).join(' · ')
            }}</span>
          </li>
        </ul>
      </div>
    </section>
  </div>
</template>
