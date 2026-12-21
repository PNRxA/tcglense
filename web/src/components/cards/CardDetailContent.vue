<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import CardImageZoom from '@/components/cards/CardImageZoom.vue'
import CardMetaList from '@/components/cards/CardMetaList.vue'
import ManaSymbols from '@/components/cards/ManaSymbols.vue'
import CardPriceSummary from '@/components/cards/CardPriceSummary.vue'
import CollectionControls from '@/components/collection/CollectionControls.vue'
import SetPriceAlertButton from '@/components/alerts/SetPriceAlertButton.vue'
import PrintCardButton from '@/components/printers/PrintCardButton.vue'
import SendToDisplayButton from '@/components/cardDisplays/SendToDisplayButton.vue'
import CardLegalities from '@/components/cards/CardLegalities.vue'
import CardTags from '@/components/cards/CardTags.vue'
import CardPrints from '@/components/cards/CardPrints.vue'
import CardCombos from '@/components/cards/CardCombos.vue'
import CardRulings from '@/components/cards/CardRulings.vue'
import CardSealedProducts from '@/components/products/CardSealedProducts.vue'
import CardDecks from '@/components/decks/CardDecks.vue'
import CardBinderRefs from '@/components/binders/CardBinderRefs.vue'
import CardBuyLinks from '@/components/cards/CardBuyLinks.vue'
import CardReferenceLinks from '@/components/cards/CardReferenceLinks.vue'
import PriceChart from '@/components/cards/PriceChart.vue'
import { Skeleton } from '@/components/ui/skeleton'
import { useCardQuery } from '@/composables/useCatalog'
import { getPriceHistory, type AlertFinish } from '@/lib/api'
import { cardAlertFinishes } from '@/lib/alertFinishes'
import { formatReleaseLabel } from '@/lib/releaseDate'
import { hasFaceImages } from '@/lib/cardFaces'

// The body of a card's detail — image(s), rules text, prices + history, collection and
// wish-list count controls, other printings — shared verbatim by the full page
// (CardDetailView) and the browse-grid modal (CardDetailDialog). Page chrome (meta
// tags, breadcrumb/back link, the modal frame) stays with the callers; both fetch the
// same ['card', game, id] key, so the page and an overlay never double-fetch.
//
// Layout: a full-width header (name, mana cost, type, at-a-glance chips) over a
// two-column body — a left rail holding the image plus everything price/ownership
// shaped (price tiles, collection + wish-list steppers, buy links), and a main column
// for the knowledge: rules text, details, price history, printings, sealed products.
// The rail itself is vertical on phones and md+, but splits image | price-stack across
// the ~640-768px band where a full-width image would otherwise fill the screen (#573).
const props = defineProps<{ game: string; id: string }>()
const game = toRef(props, 'game')
const id = toRef(props, 'id')

const cardQuery = useCardQuery(game, id)

const card = computed(() => cardQuery.data.value)
// A future release date reads as "Releases …", a past one as "Released …", so an as-yet-unreleased
// (freshly-previewed) printing shows when it's due rather than claiming it already came out.
const releaseLabel = computed(() => formatReleaseLabel(card.value?.released_at))
// "Not found" once the fetch has settled without a card — not merely on `isError`: a 2xx
// with an empty body resolves to `undefined` data with `isError` false, which would
// otherwise sit on the loading skeleton forever. `!isPending` = settled, so a pending
// cache-miss still shows the skeleton below.
const notFound = computed(
  () => cardQuery.isError.value || (!card.value && !cardQuery.isPending.value),
)

const isMultiFace = computed(() => (card.value?.faces.length ?? 0) >= 2)
// A multi-faced card's flavour text arrives as the faces' texts joined by the ingest's
// "\n//\n" separator (api `scryfall::map`); split it back into paragraphs for display.
const FLAVOR_FACE_SEPARATOR = '\n//\n'
const flavorParts = computed(() =>
  (card.value?.flavor_text ?? '').split(FLAVOR_FACE_SEPARATOR).filter((part) => part.trim()),
)
// Layouts whose faces carry their own images render one image per face (`lib/cardFaces.ts`).
const hasSeparateFaceImages = computed(() => (card.value ? hasFaceImages(card.value) : false))

// Rarity chip tint over the design system's rarity tokens, echoing the familiar TCG
// rarity metals (uncommon silver, rare gold, mythic ember); anything unrecognised
// falls back to the muted chip.
const RARITY_CHIP_CLASSES: Record<string, string> = {
  common: 'bg-muted text-foreground/80',
  uncommon: 'bg-rarity-uncommon/15 text-rarity-uncommon',
  rare: 'bg-rarity-rare/15 text-rarity-rare',
  mythic: 'bg-rarity-mythic/15 text-rarity-mythic',
}
const rarityChipClass = computed(
  () => RARITY_CHIP_CLASSES[card.value?.rarity ?? ''] ?? 'bg-muted text-foreground/80',
)

// The finishes this card is actually priced in — regular, foil and, since issue #676, etched —
// so the price-alert dialog offers only those (a regular-only card shows no finish picker).
// The rule lives in lib/alertFinishes.ts, the client mirror of the API's finish vocabulary.
const alertFinishes = computed<AlertFinish[]>(() => cardAlertFinishes(card.value?.prices))
</script>

<template>
  <p v-if="notFound" class="text-destructive py-12">Card not found.</p>

  <template v-else>
    <!-- Header: name + mana cost, type line, and the at-a-glance chips (set, number,
      rarity). On a cache-miss deep link a Skeleton stands in until the query resolves;
      the chart, prints and sealed-product sections below mount off the route params
      immediately, so they fetch in parallel rather than waiting. -->
    <header v-if="card">
      <div class="flex flex-wrap items-start justify-between gap-x-6 gap-y-2">
        <div class="min-w-0">
          <h1 class="text-3xl font-semibold tracking-tight text-balance">{{ card.name }}</h1>
          <p v-if="card.type_line" class="text-muted-foreground mt-1">{{ card.type_line }}</p>
        </div>
        <p
          v-if="card.mana_cost && !isMultiFace"
          class="bg-muted/50 shrink-0 rounded-lg border px-3 py-1.5 text-lg"
          title="Mana cost"
        >
          <ManaSymbols :text="card.mana_cost" />
        </p>
      </div>
      <div class="mt-3 flex flex-wrap items-center gap-1.5 text-xs font-medium">
        <RouterLink
          :to="`/cards/${game}/sets/${card.set_code}`"
          class="bg-muted/50 hover:bg-muted inline-flex items-center gap-1.5 rounded-md border px-2 py-1 transition-colors"
        >
          {{ card.set_name }}
          <span class="text-muted-foreground">{{ card.set_code.toUpperCase() }}</span>
        </RouterLink>
        <span class="bg-muted/50 inline-flex items-center rounded-md border px-2 py-1 tabular-nums">
          #{{ card.collector_number }}
        </span>
        <span
          v-if="card.rarity"
          class="inline-flex items-center rounded-md px-2 py-1 capitalize"
          :class="rarityChipClass"
        >
          {{ card.rarity }}
        </span>
        <span v-if="releaseLabel" class="text-muted-foreground px-1">
          {{ releaseLabel.label }}
        </span>
      </div>
    </header>
    <div v-else class="space-y-3">
      <Skeleton class="h-9 w-2/3" />
      <Skeleton class="h-5 w-1/2" />
      <Skeleton class="h-6 w-80" />
    </div>

    <!-- Rows pinned to [auto,1fr]: row 1 hugs the rail's content and row 2 (the buy links)
      absorbs the spanning main column's surplus height — auto rows would instead split
      that surplus into row 1, opening a gap between the rail and the buy links. -->
    <div
      class="mt-8 grid items-start gap-8 md:grid-cols-[minmax(0,17rem)_1fr] md:grid-rows-[auto_1fr] md:gap-y-4 lg:grid-cols-[minmax(0,20rem)_1fr]"
    >
      <!-- Left rail: the image plus everything price/ownership shaped. Below md the rail
        is one full-width band, so an uncapped image grew with the viewport — on ~640-768px
        (an unfolded foldable, a small tablet) that put a card taller than the screen ahead
        of every piece of content (issue #573). In that band the rail turns side-by-side
        instead: the image takes a fixed 18rem — its own number, not the md/lg rail widths,
        which the grid template owns — and the price/ownership stack fills the width beside
        it. Phones stay stacked, md+ returns to the vertical rail. -->
      <aside class="flex flex-col gap-4 sm:flex-row md:col-start-1 md:row-start-1 md:flex-col">
        <template v-if="card">
          <!-- Image(s): one per face only for layouts with separate face images.
            Each is clickable to enlarge it in a lightbox (issue #53). Faces sit two-up
            only on phones — from sm the column is 18rem wide, too narrow to split. -->
          <div class="shrink-0 sm:w-72 md:w-auto">
            <div class="flex gap-4" :class="hasSeparateFaceImages ? 'flex-row sm:flex-col' : ''">
              <template v-if="hasSeparateFaceImages">
                <CardImageZoom
                  v-for="(face, index) in card.faces"
                  :key="index"
                  :game="game"
                  :id="card.id"
                  :name="face.name ?? card.name"
                  :face="index"
                  class="w-full"
                />
              </template>
              <CardImageZoom
                v-else
                :game="game"
                :id="card.id"
                :name="card.name"
                :has-image="card.has_image"
                class="w-full"
              />
            </div>
          </div>

          <!-- Prices, watch, and the ownership steppers — the image's neighbour in the
            sm band, its stack-mate everywhere else. -->
          <div class="min-w-0 flex-1 space-y-4">
            <!-- Prices -->
            <CardPriceSummary :card="card" />

            <!-- Watch this card's price (issue #525). In the shared body so it shows on both
                 the full page and the browse-grid modal; shown to everyone (the dialog nudges
                 signed-out visitors to make an account). -->
            <SetPriceAlertButton
              :game="game"
              target-kind="card"
              :external-id="card.id"
              :name="card.name"
              :finishes="alertFinishes"
            />

            <!-- Print this card on a paired thermal printer. Renders nothing unless the
                 signed-in user has at least one printer (and the server has printers on). -->
            <PrintCardButton :game="game" :card="card" />

            <!-- …or show it on a paired e-paper display, on the same terms. -->
            <SendToDisplayButton :game="game" :card="card" />

            <!-- Track how many copies you own (signed-in users). -->
            <CollectionControls :game="game" :card="card" />

            <!-- …and how many you want to buy — the wish-list twin (issue #167). Both
                 gate internally on auth, so signed-out visitors see the nudges. -->
            <CollectionControls :game="game" :card="card" list="wishlist" />

            <!-- Which of your binders hold a copy of this exact printing, and on which page.
                 Signed-in only; renders nothing until a binder holds it. -->
            <CardBinderRefs :game="game" :id="card.id" />
          </div>
        </template>
        <template v-else>
          <!-- Mirrors the loaded layout, so the rail doesn't reflow when the query lands. -->
          <div class="shrink-0 sm:w-72 md:w-auto">
            <Skeleton class="aspect-[61/85] w-full rounded-[4.76%_/_3.42%]" />
          </div>
          <div class="min-w-0 flex-1 space-y-4">
            <Skeleton class="h-24 w-full" />
            <Skeleton class="h-28 w-full" />
          </div>
        </template>
      </aside>

      <!-- Main column: rules text, details, price history, printings, sealed products.
        Spans both rail rows on md+, so the buy links slot under the rail beside it. -->
      <div class="min-w-0 space-y-6 md:col-start-2 md:row-span-2 md:row-start-1">
        <template v-if="card">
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

          <!-- Per-face text breakdown for any multi-faced card (incl. split/flip). -->
          <div v-if="isMultiFace" class="grid gap-3 sm:grid-cols-2">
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

          <!-- Flavour text for a multi-faced card. There's no per-face flavour on the wire —
            the faces arrive joined by "\n//\n" (the same join `oracle_text` uses), and which
            face each part belongs to isn't recoverable when one face has none — so the parts
            render as separate paragraphs in one card beneath the face grid, never the bare
            "//" separator. -->
          <div
            v-if="isMultiFace && flavorParts.length"
            class="bg-card rounded-xl border p-4 shadow-sm"
          >
            <p
              v-for="(part, index) in flavorParts"
              :key="index"
              class="text-muted-foreground text-sm italic whitespace-pre-line"
              :class="{ 'mt-3 border-t pt-3': index > 0 }"
            >
              {{ part }}
            </p>
          </div>

          <!-- The full details list — everything the chips summarise and more. -->
          <div class="bg-card rounded-xl border p-4 shadow-sm">
            <h2 class="mb-3 text-sm font-semibold">Details</h2>
            <CardMetaList :game="game" :card="card" />
          </div>

          <!-- Per-format legality, Scryfall-style (issue #557). Rides the card payload
            (no extra fetch); renders nothing for a card with no legality data. -->
          <CardLegalities :card="card" />
        </template>
        <template v-else>
          <Skeleton class="h-24 w-full rounded-xl" />
          <Skeleton class="h-40 w-full rounded-xl" />
        </template>

        <!-- What this card does and what its artwork depicts, as community Tagger labels —
          each a link to the `otag:` / `art:` search for it. Keyed off the route id so they
          mount before the card loads; each renders nothing when the card carries no tags
          of its kind. -->
        <CardTags :game="game" :id="id" kind="oracle" />
        <CardTags :game="game" :id="id" kind="art" />

        <!-- Price history over time. Keyed off game/id, so it mounts and fetches in
          parallel with the card query above. `toggleable` adds the legend key — regular, foil
          and, on a printing priced in it, etched — so any line can be switched off; `game`
          overlays set-release markers. -->
        <PriceChart
          :query-key="['card-prices', game, id]"
          :fetcher="(range) => getPriceHistory(game, id, range)"
          :game="game"
          toggleable
        />

        <!-- This card's other printings (same gameplay object, issue #63). Keyed off the
          route id so it mounts before the card loads; renders nothing when there are none. -->
        <CardPrints :game="game" :id="id" />

        <!-- Which sealed products this card is found in / can be pulled from / may be in.
          Renders nothing when the card is in no ingested product. -->
        <CardSealedProducts :game="game" :id="id" />

        <!-- Which decks hold this card: the signed-in user's own (any printing, with a
          note when it's a different printing) and the published precons. Renders nothing
          when both are empty. -->
        <CardDecks :game="game" :id="id" />

        <!-- The combos this card is a piece of (issue #683) — curated interactions, not
          anything read off its rules text. Keyed off the route id like the rulings below;
          renders nothing when the card is in none. -->
        <CardCombos :game="game" :id="id" />

        <!-- The card's "Notes and Rules Information" (rulings, issue #522), last on the page.
          Keyed off the route id so it mounts before the card loads; renders nothing when
          there are none. -->
        <CardRulings :game="game" :id="id" :card-name="card?.name" />
      </div>

      <!-- Outbound "buy this card" links, grouped by region (issue #175), then the card's
        reference pages (Gatherer / EDHREC, issue #686). The rail's second row on md+ (right
        under the price/ownership stack) but LAST in source order, so the long store list
        doesn't push the card's actual content down on mobile. -->
      <div v-if="card" class="space-y-4 md:col-start-1 md:row-start-2">
        <CardBuyLinks :game="game" :card="card" />
        <CardReferenceLinks :game="game" :card="card" />
      </div>
    </div>
  </template>
</template>
