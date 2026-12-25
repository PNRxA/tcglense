<script setup lang="ts">
import { computed, ref } from 'vue'
import { RouterLink, useRoute } from 'vue-router'
import {
  ArrowLeft,
  ChevronDown,
  ChevronUp,
  ClipboardCopy,
  Copy,
  CopyPlus,
  FileDown,
  Globe,
  History,
  Layers,
  Lock,
  MoreVertical,
  Plus,
  Settings2,
  Trash2,
} from '@lucide/vue'
import { Button, buttonVariants } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import CardSearchBox from '@/components/cards/CardSearchBox.vue'
import CardSizeMenu from '@/components/cards/CardSizeMenu.vue'
import CardTile from '@/components/cards/CardTile.vue'
import UpdatingCue from '@/components/cards/UpdatingCue.vue'
import AddToCollectionButton from '@/components/decks/AddToCollectionButton.vue'
import DeckAddCard from '@/components/decks/DeckAddCard.vue'
import DeckBracket from '@/components/decks/DeckBracket.vue'
import DeckCardControl from '@/components/decks/DeckCardControl.vue'
import DeckCardRow from '@/components/decks/DeckCardRow.vue'
import DeckColorFilter from '@/components/decks/DeckColorFilter.vue'
import DeckCompare from '@/components/decks/DeckCompare.vue'
import DeckFormatField from '@/components/decks/DeckFormatField.vue'
import DeckLegalityBanner from '@/components/decks/DeckLegalityBanner.vue'
import DeckRotationNotice from '@/components/decks/DeckRotationNotice.vue'
import DeckMana from '@/components/decks/DeckMana.vue'
import DeckMatchRecord from '@/components/life/DeckMatchRecord.vue'
import DeckOverview from '@/components/decks/DeckOverview.vue'
import DeckOwnershipBadges from '@/components/decks/DeckOwnershipBadges.vue'
import DeckPricing from '@/components/decks/DeckPricing.vue'
import DeckRoles from '@/components/decks/DeckRoles.vue'
import DeckSectionNav from '@/components/decks/DeckSectionNav.vue'
import DeckSharedMarker from '@/components/decks/DeckSharedMarker.vue'
import DeckGoldfish from '@/components/decks/DeckGoldfish.vue'
import DeckHistory from '@/components/decks/DeckHistory.vue'
import DeckStats from '@/components/decks/DeckStats.vue'
import DeckSuggestions from '@/components/decks/DeckSuggestions.vue'
import DeckTextList from '@/components/decks/DeckTextList.vue'
import DeckToFinish from '@/components/decks/DeckToFinish.vue'
import DeckCombos from '@/components/decks/DeckCombos.vue'
import DeckTokens from '@/components/decks/DeckTokens.vue'
import DeckTileBadges from '@/components/decks/DeckTileBadges.vue'
import DeckViewMenu from '@/components/decks/DeckViewMenu.vue'
import SetUsernameDialog from '@/components/collection/SetUsernameDialog.vue'
import { useCurrency } from '@/composables/useCurrency'
import { useDeckEditor } from '@/composables/useDeckEditor'
import { useDeckLegalityQuery } from '@/composables/useDeckAnalysis'
import { useLeavingCards } from '@/composables/useLeavingCards'
import { useDeckContention } from '@/composables/useSharedCards'
import { DECK_CARD_SIZE_GRID_CLASS } from '@/lib/cardSize'
import { deckListText } from '@/lib/deckText'
import { deckSectionTargetId } from '@/lib/deckSectionNav'
import { usePageMeta } from '@/lib/seo'
import { useCardSizeStore } from '@/stores/cardSize'
import { useDeckViewStore } from '@/stores/deckView'

const props = defineProps<{ game: string; id: string }>()
const money = useCurrency()
const {
  auth,
  game,
  deckId,
  deckQuery,
  deck,
  sections,
  allCards,
  cardsBySection,
  showEmpty,
  visibleSections,
  sectionNavItems,
  rolesQuery,
  roles,
  filterQuery,
  filterColors,
  filterRole,
  filterActive,
  clearFilters,
  matchCount,
  totalCount,
  ownedInCollection,
  wantedInWishlist,
  addDeckToCollection,
  duplicateDeck,
  duplicating,
  duplicateError,
  folders,
  renameOpen,
  editName,
  editFormat,
  openRename,
  submitRename,
  deleteOpen,
  deleteError,
  deletingDeck,
  requestDeckDelete,
  confirmDeckDelete,
  move,
  exporting,
  exportError,
  exportDeck,
  shareError,
  usernameDialogOpen,
  toggleShare,
  onUsernameSaved,
  shareUrl,
  copied,
  copyShare,
  newSectionOpen,
  newSectionName,
  newSectionMaybeboard,
  submitNewSection,
  toggleSectionMaybeboard,
  renameSection,
  sectionDeleteTarget,
  sectionDeleteError,
  deletingSection,
  requestSectionDelete,
  onSectionDeleteOpenChange,
  confirmSectionDelete,
  moveSection,
} = useDeckEditor(props)
const cardSize = useCardSizeStore()
const deckView = useDeckViewStore()

// A comparison is a link (`?compare=<id>`, issue #674) and its panel lives inside the
// overview, so a page opened on one opens the overview too — otherwise the link would land
// on a page showing no comparison at all. Decided once, at setup, so the first paint is
// already the expanded one; it writes the remembered choice, which the toggle can undo.
const route = useRoute()
if (typeof route.query.compare === 'string' && /^\d+$/.test(route.query.compare)) {
  deckView.setOverviewExpanded(true)
}

usePageMeta({ title: computed(() => deck.value?.name ?? 'Deck'), noindex: true })

// Format legality (issues #557/#596): the server's verdict over the deck PROPER — a card
// sitting in a maybeboard is under consideration, so a banned one there shouldn't declare
// the deck illegal (issue #570) — or null when the deck's format isn't a legality-tracked
// one. It moved server-side so a CLI can ask the same question; the deck's own writes
// invalidate it (see `invalidateDeckAnalysis`), so the banner tracks edits.
const legalityQuery = useDeckLegalityQuery(game, deckId)
const legality = computed(() => legalityQuery.data.value?.data ?? null)
const { leavesStandard } = useLeavingCards(legality)

// Copies another deck wants too (issue #762): the all-decks shared-cards read, fetched once
// and shared across deck pages, marks each contended row "Shared".
const { contentionFor } = useDeckContention(game, deckId)

// The History panel (issue #764) — snapshots of this deck — opens from the settings menu.
const historyOpen = ref(false)

// The whole deck as a paste-ready text list, for the text view's copy button.
const copiedList = ref(false)
function copyDeckList() {
  const text = deckListText(visibleSections.value, cardsBySection.value)
  if (!text) return
  void navigator.clipboard.writeText(text).then(() => {
    copiedList.value = true
    setTimeout(() => (copiedList.value = false), 2000)
  })
}
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <div
      v-if="auth.sessionResolved && !auth.isAuthenticated"
      class="mx-auto max-w-md py-16 text-center"
    >
      <div class="bg-muted mx-auto flex size-12 items-center justify-center rounded-lg">
        <Layers class="size-6" aria-hidden="true" />
      </div>
      <h1 class="mt-4 text-xl font-semibold">Sign in to view this deck</h1>
      <div class="mt-6 flex justify-center gap-3">
        <RouterLink
          :class="buttonVariants()"
          :to="{ path: '/login', query: { redirect: `/decks/${game}/${id}` } }"
          >Sign in</RouterLink
        >
      </div>
    </div>

    <LoadingRow v-else-if="deckQuery.isPending.value" label="Loading deck…" />
    <!-- `isLoadingError`, not `isError`: "couldn't be found" is the answer for a deck that never
         loaded. A failed *background* refetch keeps `data`, and telling someone their open deck
         doesn't exist because one refresh hiccuped is the worst version of issue #622. -->
    <p v-else-if="deckQuery.isLoadingError.value" class="text-muted-foreground py-16 text-center">
      This deck couldn't be found.
      <RouterLink :to="`/decks/${game}`" class="text-primary underline"
        >Back to your decks</RouterLink
      >
    </p>

    <template v-else-if="deck">
      <!-- Header -->
      <RouterLink
        :to="`/decks/${game}`"
        class="text-muted-foreground hover:text-foreground mb-3 inline-flex md:hidden items-center gap-1 text-sm"
      >
        <ArrowLeft class="size-4" /> All decks
      </RouterLink>

      <StaleNotice
        v-if="deckQuery.isRefetchError.value"
        label="Couldn't refresh — showing this deck as it last loaded."
      />

      <header class="mb-5 flex flex-wrap items-start justify-between gap-3">
        <div class="min-w-0 flex-1 basis-80">
          <h1 class="truncate text-2xl font-semibold tracking-tight">{{ deck.name }}</h1>
          <!-- The totals describe the deck proper; anything parked in a maybeboard gets its
            own trailing clause so it never silently inflates "how big is this deck". -->
          <p class="text-muted-foreground mt-1 text-sm">
            {{ deck.summary.total_cards }} card{{ deck.summary.total_cards === 1 ? '' : 's' }}
            <span v-if="deck.format"> · {{ deck.format }}</span>
            <span v-if="money.formatUsd(deck.summary.total_value_usd)">
              · {{ money.formatUsd(deck.summary.total_value_usd) }}</span
            >
            <span v-if="deck.maybeboard_summary.total_cards > 0">
              · +{{ deck.maybeboard_summary.total_cards }} maybeboard</span
            >
          </p>
        </div>
        <!-- The facts with a link of their own take a full-width line: under the title on a
             narrow screen, under the title and its buttons once those share a row. -->
        <div class="flex basis-full flex-wrap gap-x-6 gap-y-1 empty:hidden lg:order-last lg:-mt-2">
          <!-- What's still to buy for this deck, priced (issue #675) — its share of the
               shortfall across every deck, linking to the shopping list scoped to it. Hidden
               for an empty deck: nothing to finish. -->
          <DeckToFinish v-if="deck.summary.total_cards > 0" :game="game" :deck-id="deck.id" />
          <!-- How this deck has actually done in games tracked with the life counter. Renders
               nothing until it has been played, so a deck page never grows an empty 0-0 line. -->
          <DeckMatchRecord :game="game" :deck-id="deck.id" />
        </div>

        <div class="flex flex-wrap items-center gap-1 sm:gap-2">
          <!-- Share -->
          <Popover>
            <PopoverTrigger as-child>
              <Button variant="outline" size="sm">
                <component :is="deck.is_public ? Globe : Lock" class="size-4" />
                {{ deck.is_public ? 'Public' : 'Share' }}
              </Button>
            </PopoverTrigger>
            <PopoverContent align="end" class="w-72 p-3">
              <p class="text-sm font-medium">Public sharing</p>
              <p class="text-muted-foreground mt-1 text-xs">
                A public deck is viewable by anyone with the link.
              </p>
              <Button
                class="mt-3 w-full"
                size="sm"
                :variant="deck.is_public ? 'outline' : 'default'"
                @click="toggleShare"
              >
                {{ deck.is_public ? 'Make private' : 'Make public' }}
              </Button>
              <p v-if="shareError" class="text-destructive mt-2 text-xs">{{ shareError }}</p>
              <div v-if="deck.is_public && shareUrl" class="mt-3">
                <div class="flex items-center gap-1.5">
                  <input
                    :value="shareUrl"
                    readonly
                    class="border-input bg-muted min-w-0 flex-1 truncate rounded-md border px-2 py-1 text-xs"
                  />
                  <Button variant="outline" size="icon" aria-label="Copy link" @click="copyShare">
                    <Copy class="size-4" />
                  </Button>
                </div>
                <p v-if="copied" class="text-muted-foreground mt-1 text-xs">Copied!</p>
                <RouterLink
                  :to="`/u/${deck.handle}/decks/${deck.id}`"
                  class="text-primary mt-2 inline-block text-xs underline"
                  >View public page</RouterLink
                >
              </div>
            </PopoverContent>
          </Popover>
          <SetUsernameDialog v-model:open="usernameDialogOpen" @saved="onUsernameSaved" />

          <!-- "I bought this": every card of the deck proper and its sideboard into the
            collection, on top of what's owned (the maybeboards stay out, as in the totals
            above). Hidden for an empty deck — there is nothing to add. -->
          <AddToCollectionButton
            v-if="deck.summary.total_cards > 0"
            :game="game"
            :copies="deck.summary.total_cards"
            note="Every card in this deck, from every section except its maybeboards."
            :submit="addDeckToCollection"
          />

          <DropdownMenu>
            <DropdownMenuTrigger as-child>
              <Button variant="outline" size="sm" :disabled="exporting">
                <FileDown class="hidden size-4 sm:block" /> Export
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuLabel>Export deck</DropdownMenuLabel>
              <DropdownMenuSeparator />
              <DropdownMenuItem @select="exportDeck('archidekt')">Archidekt CSV</DropdownMenuItem>
              <DropdownMenuItem @select="exportDeck('moxfield')">Moxfield CSV</DropdownMenuItem>
              <DropdownMenuItem @select="exportDeck('moxfield-text')"
                >Moxfield plain text</DropdownMenuItem
              >
            </DropdownMenuContent>
          </DropdownMenu>

          <!-- Settings -->
          <DropdownMenu>
            <DropdownMenuTrigger as-child>
              <Button variant="outline" size="icon-sm" aria-label="Deck settings"
                ><Settings2 class="size-4"
              /></Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem @click="openRename"
                ><Settings2 class="size-4" /> Rename / format</DropdownMenuItem
              >
              <!-- "Make a v2" (issue #674): a private copy in this folder, opened on
                success. No confirmation — a copy is a deck you can delete, unlike the
                additive collection write above. -->
              <DropdownMenuItem :disabled="duplicating" @click="duplicateDeck"
                ><CopyPlus class="size-4" /> Duplicate deck</DropdownMenuItem
              >
              <!-- Snapshots and restore (issue #764): private, so only on this owner's page. -->
              <DropdownMenuItem @click="historyOpen = true"
                ><History class="size-4" /> History &amp; snapshots</DropdownMenuItem
              >
              <DropdownMenuSeparator />
              <DropdownMenuLabel>Move to folder</DropdownMenuLabel>
              <DropdownMenuItem v-if="deck.folder_id != null" @click="move(null)"
                >Remove from folder</DropdownMenuItem
              >
              <DropdownMenuItem
                v-for="folder in folders.filter((f) => f.id !== deck?.folder_id)"
                :key="folder.id"
                @click="move(folder.id)"
                >{{ folder.name }}</DropdownMenuItem
              >
              <DropdownMenuSeparator />
              <DropdownMenuItem class="text-destructive" @click="requestDeckDelete"
                ><Trash2 class="size-4" /> Delete deck</DropdownMenuItem
              >
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </header>
      <p v-if="exportError" class="text-destructive -mt-3 mb-4 text-sm" aria-live="polite">
        {{ exportError }}
      </p>
      <p v-if="duplicateError" class="text-destructive -mt-3 mb-4 text-sm" aria-live="polite">
        {{ duplicateError }}
      </p>

      <!-- The overview (the one collapsible between the header and the list): collapsed, a
        strip of chips summarising every panel below; expanded, the panels themselves. The
        description names what the stack holds, beside the slot that holds it. -->
      <DeckOverview
        :game="game"
        :deck-id="deck.id"
        :format="deck.format"
        :legality="legality"
        :legality-pending="legalityQuery.isPending.value"
        :total-cards="deck.summary.total_cards"
        description="Format legality, the estimated bracket, deck analytics, card roles, the mana base, where the money is, cards you own that fit, a test hand and a comparison with another deck."
        @collapse="filterRole = null"
      >
        <!-- Is this deck legal in its format? (issue #557) — a verdict the server works out
        (#596), so it arrives after the deck does and says so while it's on its way. -->
        <p
          v-if="legalityQuery.isPending.value"
          class="text-muted-foreground col-span-full mb-4 text-sm"
        >
          <UpdatingCue label="Checking format legality…" />
        </p>
        <DeckLegalityBanner v-else-if="legality" :legality="legality" class="col-span-full mb-4" />
        <DeckRotationNotice
          v-if="legality?.rotation"
          :rotation="legality.rotation"
          class="col-span-full mb-4"
        />

        <div>
          <!-- Estimated Commander bracket — renders nothing for a deck in any other format,
        and nothing at all until the deck has cards in it (an empty list has no power
        level to read). -->
          <DeckBracket
            v-if="deck.summary.total_cards > 0"
            :game="game"
            :deck-id="deck.id"
            :format="deck.format"
          />

          <DeckStats :game="game" :deck-id="deck.id" :sections="sections" />

          <!-- What the deck's cards *do* (issue #671). The bars double as a filter for the card
        list below, which is why the query lives in the editor engine rather than in here. -->
          <DeckRoles
            v-model:role="filterRole"
            :game="game"
            :roles="roles"
            :pending="rolesQuery.isPending.value"
            :failed="rolesQuery.isLoadingError.value"
            :stale="rolesQuery.isRefetchError.value"
          />
        </div>

        <div>
          <!-- Colour sources against pip requirements (issue #670). Hidden for an empty deck,
        which has nothing to cast and nothing to cast it with. -->
          <DeckMana v-if="deck.summary.total_cards > 0" :game="game" :deck-id="deck.id" />

          <!-- Where the money is (issue #672): the value per card, the cheapest printing of
        each, and the swaps that would realise the saving. Nothing to price in an empty deck. -->
          <DeckPricing v-if="deck.summary.total_cards > 0" :game="game" :deck-id="deck.id" />

          <!-- Cards you already own that the deck could play (issue #684): in its colours, legal
        in its format, not in it yet, most popular first. Owner-only — it reads the caller's
        collection — and hidden for an empty deck, which has no colours to fit. -->
          <DeckSuggestions
            v-if="deck.summary.total_cards > 0"
            :game="game"
            :deck-id="deck.id"
            :sections="sections"
            :cards="allCards"
          />

          <!-- Goldfish a sample hand (issue #596). -->
          <DeckGoldfish :game="game" :deck-id="deck.id" />
        </div>

        <!-- What changed against another of your decks (issue #674). Keyed on the deck id so
        navigating v1 → v2 (as the Duplicate action does) remounts it with a fresh pick. -->
        <DeckCompare
          :key="deck.id"
          class="col-span-full mt-0 mb-6"
          :game="game"
          :deck-id="deck.id"
        />
      </DeckOverview>

      <!-- Add cards -->
      <DeckAddCard
        class="mb-6"
        :game="game"
        :deck-id="deck.id"
        :sections="sections"
        :cards="allCards"
      />

      <!-- Card list controls (issue #562): text + colour filters narrow the sections below
        (client-side — the whole deck is already loaded); the size menu writes the shared
        display preference. Deck actions (add section, show empty) sit at the row's end. -->
      <div class="mb-4 flex flex-wrap items-center gap-x-3 gap-y-2">
        <CardSearchBox
          v-if="allCards.length > 0"
          v-model="filterQuery"
          class="w-full sm:w-60 lg:w-44 xl:w-60"
          placeholder="Filter cards…"
          aria-label="Filter cards by name, type, text, set, number, rarity, or language"
        />
        <DeckColorFilter v-if="allCards.length > 0" v-model="filterColors" />
        <DeckViewMenu />
        <!-- The size menu only means anything for the image grid; the list and text views
          set their own density. -->
        <CardSizeMenu v-if="deckView.mode === 'grid'" />
        <Button
          v-if="deckView.mode === 'text' && allCards.length > 0"
          variant="outline"
          size="sm"
          @click="copyDeckList"
        >
          <ClipboardCopy class="size-4" /> {{ copiedList ? 'Copied!' : 'Copy list' }}
        </Button>
        <div class="ml-auto flex flex-wrap items-center gap-3">
          <Dialog v-model:open="newSectionOpen">
            <DialogTrigger as-child>
              <Button variant="outline" size="sm"><Plus class="size-4" /> Add section</Button>
            </DialogTrigger>
            <DialogContent
              class="bg-background w-[min(92vw,24rem)] rounded-xl border p-6 shadow-xl"
            >
              <DialogTitle>New section</DialogTitle>
              <DialogDescription>Add a custom category to sort cards into.</DialogDescription>
              <form class="mt-2 space-y-3" @submit.prevent="submitNewSection">
                <Input v-model="newSectionName" placeholder="Section name" autofocus />
                <label class="text-muted-foreground flex items-start gap-2 text-sm">
                  <input
                    v-model="newSectionMaybeboard"
                    type="checkbox"
                    class="mt-0.5 rounded border"
                  />
                  <span>
                    Maybeboard
                    <span class="block text-xs">
                      Cards here are kept out of the deck's card count, value, legality, and
                      analytics.
                    </span>
                  </span>
                </label>
                <div class="flex justify-end gap-2">
                  <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
                  <Button type="submit" :disabled="!newSectionName.trim()">Add</Button>
                </div>
              </form>
            </DialogContent>
          </Dialog>
          <label class="text-muted-foreground flex items-center gap-1.5 text-sm">
            <input v-model="showEmpty" type="checkbox" class="rounded border" />
            Show empty sections
          </label>
        </div>
      </div>
      <p v-if="filterActive" class="text-muted-foreground mb-4 text-sm" aria-live="polite">
        Showing {{ matchCount }} of {{ totalCount }} card{{ totalCount === 1 ? '' : 's' }}.
        <button type="button" class="text-primary underline" @click="clearFilters">
          Clear filters
        </button>
      </p>

      <p
        v-if="visibleSections.length === 0 && filterActive"
        class="text-muted-foreground py-12 text-center"
      >
        No cards in this deck match your filter.
      </p>
      <p v-else-if="visibleSections.length === 0" class="text-muted-foreground py-12 text-center">
        This deck is empty. Use the box above to add cards, or show the empty sections to sort into.
      </p>

      <!-- Sections -->
      <div v-if="visibleSections.length > 0">
        <DeckSectionNav :items="sectionNavItems" />
        <div class="min-w-0">
          <section
            v-for="(section, index) in visibleSections"
            :id="deckSectionTargetId(section.id)"
            :key="section.id"
            class="mb-8 scroll-mt-16"
          >
            <div class="mb-3 flex items-center justify-between gap-2 border-b pb-1.5">
              <div class="flex items-center gap-2">
                <h2 class="font-medium">{{ section.name }}</h2>
                <span class="text-muted-foreground text-sm"
                  >({{ cardsBySection.get(section.id)?.length ?? 0 }})</span
                >
                <span
                  v-if="section.is_maybeboard"
                  class="text-muted-foreground rounded-md border px-1.5 py-0.5 text-xs font-medium"
                  title="Cards here are not counted in the deck's totals, legality, or analytics"
                  >Maybeboard</span
                >
              </div>
              <div class="flex items-center gap-0.5">
                <!-- Reordering is disabled while a filter narrows the list: the visible
                  neighbour may not be the real neighbour (hidden sections in between). -->
                <button
                  class="text-muted-foreground hover:text-foreground rounded p-1 disabled:opacity-30"
                  aria-label="Move section up"
                  :disabled="index === 0 || filterActive"
                  @click="moveSection(section.id, -1)"
                >
                  <ChevronUp class="size-4" />
                </button>
                <button
                  class="text-muted-foreground hover:text-foreground rounded p-1 disabled:opacity-30"
                  aria-label="Move section down"
                  :disabled="index === visibleSections.length - 1 || filterActive"
                  @click="moveSection(section.id, 1)"
                >
                  <ChevronDown class="size-4" />
                </button>
                <DropdownMenu>
                  <DropdownMenuTrigger
                    class="text-muted-foreground hover:text-foreground rounded p-1"
                    aria-label="Section actions"
                  >
                    <MoreVertical class="size-4" />
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end">
                    <DropdownMenuItem @click="renameSection(section.id, section.name)"
                      >Rename</DropdownMenuItem
                    >
                    <DropdownMenuItem
                      @click="toggleSectionMaybeboard(section.id, !section.is_maybeboard)"
                      >{{
                        section.is_maybeboard ? 'Count in deck' : 'Treat as maybeboard'
                      }}</DropdownMenuItem
                    >
                    <DropdownMenuItem
                      class="text-destructive"
                      @click="requestSectionDelete(section.id, section.name)"
                      >Delete section</DropdownMenuItem
                    >
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
            </div>

            <p
              v-if="(cardsBySection.get(section.id)?.length ?? 0) === 0"
              class="text-muted-foreground text-sm"
            >
              No cards here yet.
            </p>
            <!-- Text view (issue #570): names and counts only, no controls — it's for
              reading and copying the list, and the other two modes are one menu click away. -->
            <DeckTextList
              v-else-if="deckView.mode === 'text'"
              :game="game"
              :entries="cardsBySection.get(section.id) ?? []"
            />

            <!-- Compact list view: the same per-card controls and indicators as the grid,
              in aligned columns instead of over artwork. -->
            <div v-else-if="deckView.mode === 'list'" class="-mx-1.5 divide-y">
              <DeckCardRow
                v-for="entry in cardsBySection.get(section.id) ?? []"
                :key="`${entry.card.id}-${entry.section_id}`"
                :game="game"
                :entry="entry"
                :legality-status="legality?.card_statuses[entry.card.id] ?? null"
                :leaving-standard="leavesStandard(entry.card.id)"
              >
                <template #control>
                  <DeckCardControl
                    :game="game"
                    :deck-id="deck.id"
                    :section-id="entry.section_id"
                    :card="entry.card"
                    :quantity="entry.quantity"
                    :foil-quantity="entry.foil_quantity"
                    :sections="sections"
                  />
                </template>
                <template #badges>
                  <DeckSharedMarker
                    v-if="contentionFor(entry.card.id, section.is_maybeboard)"
                    :game="game"
                    :contention="contentionFor(entry.card.id, section.is_maybeboard)!"
                  />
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
                  <!-- The copy control, the ownership chips and the format-legality breach
                    chip (issue #557) all share the tile's bottom strip, which keeps them
                    apart at any tile size; the banner above carries the full explanation of
                    a breach. -->
                  <DeckTileBadges
                    :legality-status="legality?.card_statuses[entry.card.id] ?? null"
                    :leaving-standard="leavesStandard(entry.card.id)"
                  >
                    <!-- Ownership indicators, stacked directly above the deck count they
                      qualify: how many of this card you own (collection) and want (wish
                      list), each shown only when non-zero. -->
                    <template #ownership>
                      <DeckSharedMarker
                        v-if="contentionFor(entry.card.id, section.is_maybeboard)"
                        :game="game"
                        :contention="contentionFor(entry.card.id, section.is_maybeboard)!"
                        overlay
                      />
                      <DeckOwnershipBadges
                        :owned="ownedInCollection(entry.card.id)"
                        :wanted="wantedInWishlist(entry.card.id)"
                      />
                    </template>
                    <template #control>
                      <DeckCardControl
                        :game="game"
                        :deck-id="deck.id"
                        :section-id="entry.section_id"
                        :card="entry.card"
                        :quantity="entry.quantity"
                        :foil-quantity="entry.foil_quantity"
                        :sections="sections"
                      />
                    </template>
                  </DeckTileBadges>
                </template>
              </CardTile>
            </div>
          </section>
        </div>
      </div>

      <!-- What these cards do together: the curated combos the deck can assemble, and the
        ones it is one card short of. Above the packing list because it's about the deck
        itself, and hidden entirely for an empty deck. -->
      <DeckCombos v-if="deck.summary.total_cards > 0" :game="game" :deck-id="deck.id" />

      <!-- What this deck needs that isn't in it: the tokens and emblems its cards make.
        Last on the page because it's the packing list, not the deck — and hidden entirely
        for an empty deck, which makes nothing. -->
      <DeckTokens v-if="deck.summary.total_cards > 0" :game="game" :deck-id="deck.id" />

      <DeckHistory :key="deck.id" v-model:open="historyOpen" :game="game" :deck-id="deck.id" />

      <!-- Rename deck dialog -->
      <Dialog v-model:open="renameOpen">
        <DialogContent class="bg-background w-[min(92vw,24rem)] rounded-xl border p-6 shadow-xl">
          <DialogTitle>Edit deck</DialogTitle>
          <form class="mt-2 space-y-3" @submit.prevent="submitRename">
            <Input v-model="editName" placeholder="Deck name" />
            <DeckFormatField v-model="editFormat" :game="game" />
            <div class="flex justify-end gap-2">
              <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
              <Button type="submit" :disabled="!editName.trim()">Save</Button>
            </div>
          </form>
        </DialogContent>
      </Dialog>

      <Dialog :open="sectionDeleteTarget != null" @update:open="onSectionDeleteOpenChange">
        <DialogContent class="bg-background w-[min(92vw,24rem)] rounded-xl border p-6 shadow-xl">
          <DialogTitle>Delete {{ sectionDeleteTarget?.name }}?</DialogTitle>
          <DialogDescription v-if="sectionDeleteTarget?.count">
            Its {{ sectionDeleteTarget.count }} card
            {{ sectionDeleteTarget.count === 1 ? 'entry moves' : 'entries move' }} to the first
            remaining section.
          </DialogDescription>
          <DialogDescription v-else>
            This empty section will be permanently deleted.
          </DialogDescription>
          <p v-if="sectionDeleteError" class="text-destructive text-sm" aria-live="polite">
            {{ sectionDeleteError }}
          </p>
          <div class="mt-2 flex justify-end gap-2">
            <DialogClose :class="buttonVariants({ variant: 'ghost' })" :disabled="deletingSection">
              Cancel
            </DialogClose>
            <Button variant="destructive" :disabled="deletingSection" @click="confirmSectionDelete">
              {{ deletingSection ? 'Deleting…' : 'Delete section' }}
            </Button>
          </div>
        </DialogContent>
      </Dialog>

      <Dialog v-model:open="deleteOpen">
        <DialogContent class="bg-background w-[min(92vw,24rem)] rounded-xl border p-6 shadow-xl">
          <DialogTitle>Delete {{ deck.name }}?</DialogTitle>
          <DialogDescription>
            This permanently deletes the deck, its sections, and every card entry. This action
            cannot be undone.
          </DialogDescription>
          <p v-if="deleteError" class="text-destructive text-sm" aria-live="polite">
            {{ deleteError }}
          </p>
          <div class="mt-2 flex justify-end gap-2">
            <DialogClose :class="buttonVariants({ variant: 'ghost' })" :disabled="deletingDeck">
              Cancel
            </DialogClose>
            <Button variant="destructive" :disabled="deletingDeck" @click="confirmDeckDelete">
              {{ deletingDeck ? 'Deleting…' : 'Delete deck' }}
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </template>
  </div>
</template>
