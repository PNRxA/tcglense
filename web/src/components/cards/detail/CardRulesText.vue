<script setup lang="ts">
import { computed } from 'vue'
import ManaSymbols from '@/components/cards/ManaSymbols.vue'
import type { CardDetailOrTile } from '@/lib/api'

// What the card says: rules and flavour text for a single-faced card, one panel per face (then
// the shared flavour text) for a multi-faced one.
const props = defineProps<{ game: string; card: CardDetailOrTile }>()

const isMultiFace = computed(() => props.card.faces.length >= 2)
// A multi-faced card's flavour text arrives as the faces' texts joined by the ingest's
// "\n//\n" separator (api `scryfall::map`); split it back into paragraphs for display.
const FLAVOR_FACE_SEPARATOR = '\n//\n'
const flavorParts = computed(() =>
  (props.card.flavor_text ?? '').split(FLAVOR_FACE_SEPARATOR).filter((part) => part.trim()),
)
</script>

<template>
  <!-- `empty:hidden`: a card with no text (a basic land, a token) leaves no gap above its details. -->
  <div class="space-y-4 empty:hidden">
    <!-- Oracle text (single-faced cards; multi-faced show text per face below).
      The block also stands for a vanilla creature with nothing but flavour text,
      hence the either-or gate. -->
    <div
      v-if="!isMultiFace && (card.oracle_text || card.flavor_text)"
      class="bg-card rounded-xl border p-4 shadow-sm"
    >
      <p v-if="card.oracle_text" class="text-sm leading-relaxed whitespace-pre-line">
        <ManaSymbols :text="card.oracle_text" keywords :game="game" :card-name="card.name" />
      </p>
      <!-- Flavour text sits in italics beneath the rules, as it's printed (#673). The
        gap is bound rather than overridden: `mt-3` + `mt-0` on one element resolves by
        stylesheet order, not attribute order, so only one of them may ever be emitted. -->
      <p
        v-if="card.flavor_text"
        class="text-muted-foreground text-sm italic whitespace-pre-line"
        :class="{ 'mt-3': card.oracle_text }"
      >
        {{ card.flavor_text }}
      </p>
    </div>

    <!-- Per-face text breakdown for any multi-faced card (incl. split/flip), side by side
      where the zone (a third of the page on a desktop) has room for two readable columns. -->
    <div v-if="isMultiFace" class="@container">
      <div class="grid grid-cols-1 gap-3 @lg:grid-cols-2">
        <div
          v-for="(face, index) in card.faces"
          :key="index"
          class="bg-card rounded-xl border p-4 shadow-sm"
        >
          <div class="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
            <p class="font-medium">{{ face.name }}</p>
            <p v-if="face.mana_cost" class="text-muted-foreground text-sm">
              <ManaSymbols :text="face.mana_cost" />
            </p>
          </div>
          <p v-if="face.type_line" class="text-muted-foreground text-sm">
            {{ face.type_line }}
          </p>
          <p v-if="face.oracle_text" class="mt-2 text-sm leading-relaxed whitespace-pre-line">
            <ManaSymbols
              :text="face.oracle_text"
              keywords
              :game="game"
              :card-name="face.name ?? card.name"
            />
          </p>
          <p
            v-if="face.power && face.toughness"
            class="text-muted-foreground mt-2 text-sm tabular-nums"
          >
            {{ face.power }} / {{ face.toughness }}
          </p>
          <p v-if="face.loyalty" class="text-muted-foreground mt-2 text-sm tabular-nums">
            Loyalty {{ face.loyalty }}
          </p>
        </div>
      </div>
    </div>

    <!-- Flavour text for a multi-faced card. There's no per-face flavour on the wire —
      the faces arrive joined by "\n//\n" (the same join `oracle_text` uses), and which
      face each part belongs to isn't recoverable when one face has none — so the parts
      render as separate paragraphs in one card beneath the face grid, never the bare
      "//" separator. -->
    <div v-if="isMultiFace && flavorParts.length" class="bg-card rounded-xl border p-4 shadow-sm">
      <p
        v-for="(part, index) in flavorParts"
        :key="index"
        class="text-muted-foreground text-sm italic whitespace-pre-line"
        :class="{ 'mt-3 border-t pt-3': index > 0 }"
      >
        {{ part }}
      </p>
    </div>
  </div>
</template>
