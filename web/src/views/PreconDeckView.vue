<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import { RouterLink, useRouter } from 'vue-router'
import { ClipboardCopy, Copy, Layers, Package } from '@lucide/vue'
import { Button, buttonVariants } from '@/components/ui/button'
import CardSearchBox from '@/components/cards/CardSearchBox.vue'
import CardSizeMenu from '@/components/cards/CardSizeMenu.vue'
import CardTile from '@/components/cards/CardTile.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import ManaSymbols from '@/components/cards/ManaSymbols.vue'
import UpdatingCue from '@/components/cards/UpdatingCue.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import AddToCollectionButton from '@/components/decks/AddToCollectionButton.vue'
import DeckBracket from '@/components/decks/DeckBracket.vue'
import DeckCardRow from '@/components/decks/DeckCardRow.vue'
import DeckColorFilter from '@/components/decks/DeckColorFilter.vue'
import DeckGoldfish from '@/components/decks/DeckGoldfish.vue'
import DeckLegalityBanner from '@/components/decks/DeckLegalityBanner.vue'
import DeckOwnershipBadges from '@/components/decks/DeckOwnershipBadges.vue'
import DeckRoles from '@/components/decks/DeckRoles.vue'
import DeckMana from '@/components/decks/DeckMana.vue'
import DeckOverview from '@/components/decks/DeckOverview.vue'
import DeckSectionNav from '@/components/decks/DeckSectionNav.vue'
import DeckStats from '@/components/decks/DeckStats.vue'
import DeckCombos from '@/components/decks/DeckCombos.vue'
import DeckTokens from '@/components/decks/DeckTokens.vue'
import DeckTextList from '@/components/decks/DeckTextList.vue'
import DeckTileBadges from '@/components/decks/DeckTileBadges.vue'
import DeckViewMenu from '@/components/decks/DeckViewMenu.vue'
import PreconToFinish from '@/components/decks/PreconToFinish.vue'
import { useCurrency } from '@/composables/useCurrency'
import { useDeckCardDisplay } from '@/composables/useDeckCardDisplay'
import { useDeckOwnership } from '@/composables/useDeckOwnership'
import { usePreconLegalityQuery, usePreconRolesQuery } from '@/composables/useDeckAnalysis'
import { useGameName } from '@/composables/useCatalog'
import {
  useAddPreconToCollectionMutation,
  useCopyPreconMutation,
  usePreconQuery,
} from '@/composables/usePrecons'
import { ApiError } from '@/lib/api'
import { DECK_CARD_SIZE_GRID_CLASS } from '@/lib/cardSize'
import { deckListText } from '@/lib/deckText'
import { deckSectionTargetId } from '@/lib/deckSectionNav'
import { colorLettersToText } from '@/lib/mana'
import { formatReleaseLabel } from '@/lib/releaseDate'
import { PRECON_BOARDS, preconBoards } from '@/lib/precons'
import { productTypeLabel } from '@/lib/productType'
import { usePageMeta } from '@/lib/seo'
import { graph, breadcrumbList, preconCrumbs, sealedProductNode } from '@/lib/structuredData'
import { useAuthStore } from '@/stores/auth'
import { useCardSizeStore } from '@/stores/cardSize'
import { useDeckViewStore } from '@/stores/deckView'

// One preconstructed deck's full list: `/decks/:game/precons/:slug`. Public and indexable —
// a published decklist is catalog data — with one authed action, "Copy to my decks", which
// creates a normal deck of the visitor's and lands them in the builder.
//
// The card list is rendered by the *deck* display engine, not a second renderer: the API's
// boards are adapted into sections by `lib/precons`, so the filters, the section nav, the
// grid/list/text views and the card-size preference are all the ones the deck page uses, and
// this page can't drift from it.
const props = defineProps<{ game: string; slug: string }>()
const game = toRef(props, 'game')
const slug = toRef(props, 'slug')
const gameName = useGameName(game)
const money = useCurrency()
const auth = useAuthStore()
const router = useRouter()

const preconQuery = usePreconQuery(game, slug)
const precon = computed(() => preconQuery.data.value)

// Legality is fetched here rather than by a panel, because the same verdict feeds two things:
// the banner above the list and the per-card status chip on every row and tile (the deck views
// do exactly this). Null is the common case — only a precon whose *type* states a format
// (Commander, Brawl) is judged at all.
const legalityQuery = usePreconLegalityQuery(game, slug)
const legality = computed(() => legalityQuery.data.value?.data ?? null)
const cardLegalityStatus = (cardId: string) => legality.value?.card_statuses?.[cardId] ?? null

const { sections, entries } = (() => {
  const adapted = computed(() => preconBoards(precon.value?.cards ?? []))
  return {
    sections: computed(() => adapted.value.sections),
    entries: computed(() => adapted.value.entries),
  }
})()

// Card roles (issue #671), the precon address of the same read — the bars double as the
// card list's role filter, so the query lives here and not in the panel.
const rolesQuery = usePreconRolesQuery(game, slug)
const roles = computed(() => rolesQuery.data.value)

const {
  filterQuery,
  filterColors,
  filterRole,
  filterActive,
  clearFilters,
  cardsBySection,
  visibleSections,
  sectionNavItems,
  matchCount,
  totalCount,
} = useDeckCardDisplay({ cards: entries, sections, roles })

const cardSize = useCardSizeStore()
const deckView = useDeckViewStore()

// How many of each card the reader already holds (issue #707): the same "you own N / want N"
// chips the owner's deck page draws, over the same two batched reads. A precon is public and
// the page is CDN-cached, so nothing per-user rides the precon read itself — the overlay is a
// second, authed request that the holdings seam skips while signed out (every count is then
// zero and no chip renders), and the add-to-collection write below refreshes it.
const { ownedInCollection, wantedInWishlist } = useDeckOwnership(game, entries)

// "released 14 Nov 2026" / "releases 14 Nov 2026" — MTGJSON ships upcoming sets, and the
// browse defaults to newest-first, so a precon that hasn't come out yet leads the grid. The
// shared helper flips the verb by tense (and parses the date as local midnight, so the day
// doesn't slip a timezone).
const releaseLabel = computed(() => {
  const label = formatReleaseLabel(precon.value?.released_at, 'short')?.label
  // Only the leading verb is lowercased: this sits mid-sentence in the meta line, but the
  // month keeps its capital ("released Jun 20, 2024", not "jun").
  return label ? label.charAt(0).toLowerCase() + label.slice(1) : null
})

const identityText = computed(() => {
  const letters = precon.value?.color_identity
  if (!letters) return ''
  return letters.length ? colorLettersToText(letters) : '{C}'
})

/** Copy the whole list to the clipboard from the text view, as the deck pages do. */
const copiedList = ref(false)
function copyDeckList() {
  const text = deckListText(visibleSections.value, cardsBySection.value)
  if (!text) return
  void navigator.clipboard.writeText(text).then(() => {
    copiedList.value = true
    setTimeout(() => (copiedList.value = false), 2000)
  })
}

// Copy into the visitor's own decks. Offered to any signed-in visitor; gate on
// `sessionResolved` so the button doesn't flash in and out while the session restores.
const copyMutation = useCopyPreconMutation()
const copyError = ref('')
const canCopy = computed(() => auth.sessionResolved && auth.isAuthenticated)

async function copyToMyDecks() {
  copyError.value = ''
  try {
    const created = await copyMutation.mutateAsync({ game: game.value, slug: slug.value })
    void router.push(`/decks/${created.game}/${created.id}`)
  } catch (error) {
    copyError.value =
      error instanceof ApiError ? error.message : 'The deck could not be copied. Please retry.'
  }
}

// "I bought this precon": every card in the box into the visitor's collection, on top of what
// they own. Shares the copy button's sign-in gate; the button itself confirms first, since the
// write is additive. The copies named are the whole box — deck proper plus sideboard — which
// is what the server adds (a precon has no maybeboard to leave out).
const addMutation = useAddPreconToCollectionMutation()
function addToCollection() {
  return addMutation.mutateAsync({ game: game.value, slug: slug.value })
}
const boxCopies = computed(() =>
  precon.value ? precon.value.card_count + precon.value.sideboard_count : 0,
)
// Name only the boards this deck actually ships: most precons have no sideboard, and a
// 60-card starter has no command zone, so a fixed "including its command zone and sideboard"
// would describe a box the reader isn't holding. The board key is the API's vocabulary,
// mirrored in `lib/precons`.
const boxNote = computed(() => {
  const cards = precon.value?.cards ?? []
  const extras: string[] = []
  if (cards.some((entry) => entry.board === PRECON_BOARDS[0])) extras.push('command zone')
  if ((precon.value?.sideboard_count ?? 0) > 0) extras.push('sideboard')
  const including = extras.length ? `, including its ${extras.join(' and ')}` : ''
  return `Every card the deck ships with${including}.`
})

// The set a deck shipped with, as the title and description word it.
const setLabel = computed(() =>
  precon.value ? (precon.value.set_name ?? precon.value.set_code.toUpperCase()) : '',
)

// A dead slug: the query resolved to nothing. Distinct from "still loading".
const notFound = computed(() => preconQuery.isError.value)

// One crumb source for the visible trail and the structured one, so the two can never say
// different things about where this page sits.
const crumbs = computed(() =>
  precon.value ? preconCrumbs(game.value, gameName.value, precon.value.name) : [],
)

usePageMeta({
  // The set disambiguates: 278 of 2,274 precon titles collide without it — eight different
  // sets each ship a "Black Deck — Welcome Deck", and ten ship "Fixed Content — Deck
  // Builder's Toolkit". Same reason CardDetailView names the set for a reprint.
  title: computed(() =>
    precon.value
      ? `${precon.value.name} — ${precon.value.deck_type} · ${setLabel.value}`
      : 'Preconstructed deck',
  ),
  description: computed(() =>
    precon.value
      ? `The full decklist for ${precon.value.name}, the ${precon.value.deck_type} from ` +
        `${setLabel.value} — ${precon.value.card_count} cards, with prices, on TCGLense.`
      : undefined,
  ),
  // A slug that resolves to nothing must not be an indexable 200 with a canonical pointing at
  // itself — that is how dead URLs accumulate in the index. `noindex` plus the dropped
  // canonical is the soft-404 signal, exactly as KeywordView does it for an unknown keyword.
  noindex: () => notFound.value,
  canonicalPath: computed(() =>
    precon.value ? `/decks/${game.value}/precons/${slug.value}` : null,
  ),
  // Breadcrumbs for the trail (this is the deepest surface in the app), plus a Product node
  // when the deck ships in a sealed product the catalog prices — the precon page is a better
  // landing for "<deck> decklist" than the product page, and today only the product page
  // carries the markup.
  jsonLd: computed(() =>
    precon.value
      ? graph(
          breadcrumbList(crumbs.value),
          // `graph()` drops nulls, so the 1,308 product-less precons need no branch — and
          // `sealedProductNode` itself returns null without a real offer. The price is the
          // product's own; `summary.total_value_usd` is a sum of singles and would be a
          // fabricated offer, which this module's header bans.
          precon.value.product
            ? sealedProductNode(
                game.value,
                precon.value.product,
                productTypeLabel(precon.value.product.product_type),
                setLabel.value,
                [],
              )
            : null,
        )
      : null,
  ),
})
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-8">
    <LoadingRow v-if="preconQuery.isPending.value" label="Loading deck…" />
    <div v-else-if="preconQuery.isError.value" class="py-20 text-center">
      <div class="bg-muted mx-auto flex size-12 items-center justify-center rounded-lg">
        <Layers class="size-6" aria-hidden="true" />
      </div>
      <h1 class="mt-4 text-xl font-semibold">Deck not found</h1>
      <p class="text-muted-foreground mt-1">We don't have a preconstructed deck with that name.</p>
      <RouterLink
        :class="[buttonVariants({ variant: 'outline' }), 'mt-6']"
        :to="`/decks/${game}/precons`"
      >
        Browse preconstructed decks
      </RouterLink>
    </div>

    <template v-else-if="precon">
      <!-- The visible trail routes through the signed-in deck surfaces, which is where a
           reader actually came from. The structured trail deliberately differs: `/decks` and
           `/decks/{game}` are `noindex`, so `preconCrumbs` roots at the `/precons` hub. -->
      <PageBreadcrumbs
        :items="[
          { label: 'Decks', to: '/decks' },
          { label: gameName, to: `/decks/${game}` },
          { label: 'Preconstructed', to: `/decks/${game}/precons` },
          { label: precon.name },
        ]"
      />

      <header class="mb-6 flex flex-wrap items-start justify-between gap-3">
        <div class="min-w-0">
          <h1 class="flex flex-wrap items-center gap-2 text-2xl font-semibold tracking-tight">
            {{ precon.name }}
            <ManaSymbols v-if="identityText" :text="identityText" class="leading-none" />
          </h1>
          <p class="text-muted-foreground mt-1 text-sm">
            {{ precon.deck_type }}
            <span v-if="precon.set_name">
              ·
              <!-- The set's PRECON page, not the card catalog's: the sibling decklists are what
                   a reader here wants next, and it is the only in-content link those pages get
                   (32 of 290 had none, so they were sitemap-only). The card set stays one hop
                   away via the breadcrumb trail. -->
              <RouterLink
                :to="`/decks/${game}/precons/sets/${precon.set_code}`"
                class="hover:underline"
              >
                {{ precon.set_name }}
              </RouterLink>
            </span>
            <span v-if="releaseLabel"> · {{ releaseLabel }}</span>
            · {{ precon.card_count }} card{{ precon.card_count === 1 ? '' : 's' }}
            <span v-if="precon.sideboard_count"> · +{{ precon.sideboard_count }} sideboard</span>
            <span v-if="money.formatUsd(precon.summary.total_value_usd)">
              · singles worth {{ money.formatUsd(precon.summary.total_value_usd) }}</span
            >
          </p>
        </div>
        <div class="flex shrink-0 flex-col items-end gap-1">
          <div class="flex flex-wrap items-center gap-2">
            <!-- The sealed product it ships in, when the catalog has it: its price is what
              the deck costs to buy, next to what its singles are worth. -->
            <RouterLink
              v-if="precon.product"
              :class="buttonVariants({ variant: 'outline', size: 'sm' })"
              :to="`/sealed/${game}/${precon.product.id}`"
            >
              <Package class="size-4" aria-hidden="true" />
              <span v-if="money.formatUsd(precon.product.prices.usd)">
                Buy sealed · {{ money.formatUsd(precon.product.prices.usd) }}
              </span>
              <span v-else>Sealed product</span>
            </RouterLink>
            <AddToCollectionButton
              v-if="canCopy && boxCopies > 0"
              :game="game"
              :copies="boxCopies"
              :note="boxNote"
              :submit="addToCollection"
            />
            <Button
              v-if="canCopy"
              size="sm"
              :disabled="copyMutation.isPending.value"
              @click="copyToMyDecks"
            >
              <Copy class="size-4" aria-hidden="true" />
              {{ copyMutation.isPending.value ? 'Copying…' : 'Copy to my decks' }}
            </Button>
            <RouterLink
              v-else-if="auth.sessionResolved"
              :class="buttonVariants({ variant: 'outline', size: 'sm' })"
              :to="{ path: '/login', query: { redirect: `/decks/${game}/precons/${slug}` } }"
            >
              <Copy class="size-4" aria-hidden="true" /> Sign in to copy
            </RouterLink>
          </div>
          <p v-if="copyError" class="text-destructive max-w-xs text-right text-xs">
            {{ copyError }}
          </p>
        </div>
      </header>

      <!-- What the signed-in reader's collection still lacks of this deck, and what it costs
           (issue #762) — closed until asked, since it spends the per-user Analytics budget.
           Keyed on the slug so moving to another precon starts it closed again. -->
      <PreconToFinish
        v-if="canCopy"
        :key="slug"
        :game="game"
        :slug="slug"
        :has-sideboard="precon.sideboard_count > 0"
      />

      <!-- The same analyses a deck page shows, over the published list: the server computes
           them with the same core, so a precon and the deck you copy from it agree. Each
           renders nothing when it has no answer — legality and the bracket are null for every
           precon whose type states no format, which is most of them. They sit *above* the
           card-list controls, as they do on the owner and public deck pages — the panels
           describe the whole deck, the controls belong to the list they narrow. -->
      <!-- The verdict is a second request, so it lands after the deck does; the cue says so
           while it's on its way, as both deck pages do. It matters more here than it reads:
           the banner now renders *above* the card-list controls, so it's the difference
           between a filter box that moves because something announced was arriving and one
           that moves for no reason the reader was given. It reserves the clean verdict's
           single line exactly; a breach banner lists its cards and is taller. -->
      <DeckOverview
        :game="game"
        :precon-slug="slug"
        :format="precon.format"
        :legality="legality"
        :legality-pending="legalityQuery.isPending.value"
        :total-cards="entries.length"
        description="Format legality, the estimated bracket, deck analytics, card roles, the mana base and a test hand."
        @collapse="filterRole = null"
      >
        <p v-if="legalityQuery.isPending.value" class="text-muted-foreground mb-4 text-sm">
          <UpdatingCue label="Checking format legality…" />
        </p>
        <DeckLegalityBanner v-else-if="legality" :legality="legality" class="mb-4" />
        <DeckBracket :game="game" :precon-slug="slug" :format="precon.format" class="mb-4" />
        <DeckStats :game="game" :precon-slug="slug" :sections="sections" class="mb-4" />
        <DeckRoles
          v-model:role="filterRole"
          :game="game"
          :roles="roles"
          :pending="rolesQuery.isPending.value"
          :failed="rolesQuery.isLoadingError.value"
          :stale="rolesQuery.isRefetchError.value"
        />
        <DeckMana v-if="entries.length > 0" :game="game" :precon-slug="slug" class="mb-4" />
        <DeckGoldfish :game="game" :precon-slug="slug" class="mb-6" />
      </DeckOverview>

      <!-- Card list controls, the same set the deck pages carry. -->
      <div v-if="entries.length > 0" class="mb-4 flex flex-wrap items-center gap-x-3 gap-y-2">
        <CardSearchBox
          v-model="filterQuery"
          class="w-full sm:w-60"
          placeholder="Filter cards…"
          aria-label="Filter cards by name, type, text, set, number, rarity, or language"
        />
        <DeckColorFilter v-model="filterColors" />
        <DeckViewMenu />
        <CardSizeMenu v-if="deckView.mode === 'grid'" />
        <Button v-if="deckView.mode === 'text'" variant="outline" size="sm" @click="copyDeckList">
          <ClipboardCopy class="size-4" /> {{ copiedList ? 'Copied!' : 'Copy list' }}
        </Button>
      </div>
      <p v-if="filterActive" class="text-muted-foreground mb-4 text-sm" aria-live="polite">
        Showing {{ matchCount }} of {{ totalCount }} card{{ totalCount === 1 ? '' : 's' }}.
        <button type="button" class="text-primary underline" @click="clearFilters">
          Clear filters
        </button>
      </p>
      <p
        v-if="filterActive && visibleSections.length === 0"
        class="text-muted-foreground py-12 text-center"
      >
        No cards in this deck match your filter.
      </p>

      <div
        v-if="visibleSections.length > 0"
        class="xl:grid xl:grid-cols-[12rem_minmax(0,1fr)] xl:gap-6"
      >
        <DeckSectionNav :items="sectionNavItems" />
        <div class="min-w-0">
          <section
            v-for="section in visibleSections"
            :id="deckSectionTargetId(section.id)"
            :key="section.id"
            class="mb-8 scroll-mt-16"
          >
            <h2 class="mb-3 flex items-center gap-2 border-b pb-1.5 font-medium">
              {{ section.name }}
              <span class="text-muted-foreground text-sm"
                >({{ cardsBySection.get(section.id)?.length ?? 0 }})</span
              >
            </h2>

            <DeckTextList
              v-if="deckView.mode === 'text'"
              :game="game"
              :entries="cardsBySection.get(section.id) ?? []"
            />

            <div v-else-if="deckView.mode === 'list'" class="-mx-1.5 divide-y">
              <DeckCardRow
                v-for="entry in cardsBySection.get(section.id) ?? []"
                :key="`${entry.card.id}-${entry.section_id}`"
                :game="game"
                :entry="entry"
                :legality-status="cardLegalityStatus(entry.card.id)"
              >
                <template #control>
                  <span class="text-sm font-medium tabular-nums"
                    >×{{ entry.quantity + entry.foil_quantity }}</span
                  >
                </template>
                <template #badges>
                  <DeckOwnershipBadges
                    :owned="ownedInCollection(entry.card.id)"
                    :wanted="wantedInWishlist(entry.card.id)"
                  />
                </template>
              </DeckCardRow>
            </div>

            <div v-else class="grid gap-3" :class="DECK_CARD_SIZE_GRID_CLASS[cardSize.size]">
              <CardTile
                v-for="entry in cardsBySection.get(section.id) ?? []"
                :key="`${entry.card.id}-${entry.section_id}`"
                :game="game"
                :card="entry.card"
              >
                <template #badge>
                  <DeckTileBadges>
                    <!-- What the reader already holds, stacked above the count the deck
                      ships — the owner's deck page puts them in the same column, so the two
                      "how many?" answers read together (issue #707). -->
                    <template #ownership>
                      <DeckOwnershipBadges
                        :owned="ownedInCollection(entry.card.id)"
                        :wanted="wantedInWishlist(entry.card.id)"
                      />
                    </template>
                    <template #control>
                      <span
                        class="bg-background/90 text-foreground cursor-default rounded-md border px-1.5 py-0.5 text-xs font-medium shadow select-none tabular-nums"
                        >×{{ entry.quantity + entry.foil_quantity }}</span
                      >
                    </template>
                    <!-- Which of those copies are foil. The count beside it is every copy
                      the deck ships (the two finish rows are folded, as the copy endpoint
                      folds them), so a printing that comes partly foil says how many rather
                      than tagging the whole tile "Foil". -->
                    <template #trailing>
                      <span
                        v-if="entry.foil_quantity > 0"
                        class="bg-background/90 text-foil max-w-full truncate rounded-md border px-1.5 py-0.5 text-xs font-medium shadow select-none"
                      >
                        {{ entry.quantity > 0 ? `${entry.foil_quantity} foil` : 'Foil' }}
                      </span>
                    </template>
                  </DeckTileBadges>
                </template>
              </CardTile>
            </div>
          </section>
        </div>
      </div>

      <!-- The combos this published list can assemble, and the ones it is one card from. -->
      <DeckCombos v-if="entries.length > 0" :game="game" :precon-slug="slug" />

      <!-- The tokens this published list makes — the ones its product's token sheet holds. -->
      <DeckTokens v-if="entries.length > 0" :game="game" :precon-slug="slug" />
    </template>
  </div>
</template>
