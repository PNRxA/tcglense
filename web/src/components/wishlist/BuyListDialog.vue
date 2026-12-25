<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import {
  Check,
  ClipboardList,
  Copy,
  ExternalLink,
  LoaderCircle,
  ShoppingCart,
  TriangleAlert,
  X,
} from '@lucide/vue'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from '@/components/ui/dialog'
import { useCurrency } from '@/composables/useCurrency'
import { type BuyList, type BuyListParams, getWishlistBuyList } from '@/lib/api'
import {
  type BulkBuyOption,
  bulkBuyOptionsFor,
  buyListSummary,
  buyListText,
  truncationNote,
} from '@/lib/bulkBuy'
import { useAuthedQuery } from '@/lib/queries'

export interface BuyListSource {
  key: unknown[]
  load: (token: string) => Promise<BuyList>
}

// "Buy all" (issue #292): send the wish list — or the filtered slice of it on screen, or a
// deck's shopping list — to a store's bulk-entry page. The trigger opens a dialog that
// fetches the shopping list (`GET /api/wishlist/{game}/buy-list` by default, the listing's
// own query, so the rows are the grid's; or whatever `source` the caller plugs in — the deck
// needed page passes its `…/needed/buy-list` read, a precon's missing cards theirs, the owner's
// binder page its gaps to buy) only once open, then offers one button
// per store from `lib/bulkBuy.ts`: a **link** store
// (TCGplayer's Mass Entry) is a plain outbound anchor with the cart prefilled, and a
// **paste** store (MTG Mate) copies the list to the clipboard and opens its decklist page —
// two clicks the user can see, never a popup opened behind an async fetch that a browser
// would block. The signed-in currency orders the stores (AUD/NZD → Australia first). Beside
// the count line, a store-less "Copy list" copies the whole list (`buyListText`: the card
// `.txt` export's `N Name (SET) 123` lines, foil ` *F*`) for any game, stores or none.
const props = defineProps<{
  game: string
  /** The listing's filter params (a `q`, a set scope, the copy-count filter) when the
   * button sits on a browse grid, so "Buy all" means the rows on screen. Absent on the
   * landing, where it means the whole list — cards and sealed products alike. */
  params?: BuyListParams
  /** Nothing to buy yet (an empty list, or the grid still loading). */
  disabled?: boolean
  /** Browse grids: the rows on screen are cards, so the wanted sealed products the API
   * adds to an *unfiltered* request (a plain `/cards` browse sends no filter) are dropped
   * before the stores see the list. The landing, which shows both, leaves this off. */
  cardsOnly?: boolean
  /** Another shopping list than the wish list's: its query key (reactive pieces inside, as
   * vue-query wants) and the authed read. The deck needed page passes its own; absent, the
   * dialog reads the wish list with `params`. */
  source?: BuyListSource
  /** The trigger's label (default "Buy all") and the empty list's line (default: no wanted
   * cards match) — a source whose list means something narrower words both itself. A
   * `note` slot adds a line under the description (e.g. what the list leaves off). */
  label?: string
  emptyText?: string
  /** Shrink the trigger to its icon on a phone, at touch size (the landing's action row). */
  compact?: boolean
}>()

const open = ref(false)
const money = useCurrency()

const query = computed(() => props.params ?? {})
// Fetched only while the dialog is open, and afresh on every opening (a wanted count
// edited since is a different cart) — hence `staleTime: 0` and no cache reuse. Keyed on
// the params so a filter change is a different list.
const game = computed(() => props.game)
const source = computed<BuyListSource>(
  () =>
    props.source ?? {
      key: ['wishlist-buy-list', game.value, query.value],
      load: (token: string) => getWishlistBuyList(token, game.value, query.value),
    },
)
const options = {
  // The key is a computed over the source's pieces, so a mode/deck/filter change is a
  // different list without the caller threading refs through.
  queryKey: ['buy-list', computed(() => source.value.key)],
  queryFn: (token: string) => source.value.load(token),
  enabled: open,
  staleTime: 0,
  gcTime: 0,
}
const buyList = useAuthedQuery<BuyList>(options)

// The observer outlives the closed dialog (it is created in setup), so on a reopen the
// previous response is still in `data` while the refetch runs — show the spinner for the
// whole fetch, never a cart from before the list changed.
const loading = computed(() => buyList.isPending.value || buyList.isFetching.value)
const list = computed<BuyList | undefined>(() => {
  const data = buyList.data.value
  if (!data || !props.cardsOnly) return data
  return {
    ...data,
    products: [],
    total_products: 0,
    truncated: data.cards.length < data.total_cards,
  }
})
const storeOptions = computed<BulkBuyOption[]>(() =>
  list.value ? bulkBuyOptionsFor(props.game, list.value, money.currency.value) : [],
)
const empty = computed(
  () => !!list.value && list.value.cards.length === 0 && list.value.products.length === 0,
)
const summary = computed(() => (list.value ? buyListSummary(list.value) : ''))
const truncatedNote = computed(() => (list.value ? truncationNote(list.value) : null))

// Copying — a paste store's list, or the whole list for the standalone "Copy list" (keyed
// `COPY_ALL`). Clipboard access can be denied (insecure context / permissions); the list
// stays in the dialog for manual copying either way.
const COPY_ALL = 'list'
const copied = ref<string | null>(null)
const copyFailed = ref<string | null>(null)
async function copy(key: string, text: string) {
  copyFailed.value = null
  try {
    await navigator.clipboard.writeText(text)
    copied.value = key
    setTimeout(() => {
      if (copied.value === key) copied.value = null
    }, 2500)
  } catch {
    copied.value = null
    copyFailed.value = key
  }
}
async function pasteAndOpen(option: Extract<BulkBuyOption, { kind: 'paste' }>) {
  await copy(option.name, option.list)
  window.open(option.href, '_blank', 'noopener,noreferrer')
}
const listText = computed(() => (list.value ? buyListText(list.value) : ''))
const copyAll = () => copy(COPY_ALL, listText.value)
const copiedAnnouncement = computed(() => (copied.value ? 'List copied to the clipboard.' : ''))

// The paste list, selectable by hand when the clipboard is denied.
const shownList = ref<string | null>(null)
watch(open, (isOpen) => {
  if (!isOpen) {
    shownList.value = null
    copied.value = null
    copyFailed.value = null
  }
})
</script>

<template>
  <Dialog v-model:open="open">
    <DialogTrigger as-child>
      <Button
        variant="outline"
        :size="compact ? 'default' : 'sm'"
        :class="compact ? 'max-md:size-11 max-md:px-0 max-md:has-[>svg]:px-0' : undefined"
        :disabled="disabled"
      >
        <ShoppingCart />
        <span :class="compact ? 'max-md:sr-only' : undefined">{{ label ?? 'Buy all' }}</span>
      </Button>
    </DialogTrigger>
    <DialogContent
      class="bg-background flex max-h-[85svh] w-[min(96vw,32rem)] flex-col gap-4 overflow-y-auto rounded-xl border p-5 shadow-lg"
    >
      <div class="flex items-start justify-between gap-2">
        <DialogTitle>Buy these cards</DialogTitle>
        <DialogClose
          class="text-muted-foreground hover:text-foreground -mt-1 -mr-1 rounded-md p-1"
          aria-label="Close"
        >
          <X class="size-4" aria-hidden="true" />
        </DialogClose>
      </div>
      <DialogDescription class="text-muted-foreground text-sm">
        Send your list to a store's bulk-entry page. Prices and stock are the store's own — nothing
        is bought until you check out there.
      </DialogDescription>
      <p v-if="$slots.note" class="text-muted-foreground text-sm" data-testid="buy-list-note">
        <slot name="note" />
      </p>

      <p v-if="loading" class="text-muted-foreground flex items-center gap-2 text-sm">
        <LoaderCircle class="size-4 animate-spin" aria-hidden="true" />
        Gathering your list…
      </p>
      <p v-else-if="buyList.isError.value" class="text-destructive text-sm" aria-live="polite">
        {{ buyList.error.value?.message ?? 'Could not load your list. Please try again.' }}
      </p>
      <p v-else-if="empty" class="text-muted-foreground text-sm">
        {{ emptyText ?? 'Nothing to buy — no wanted cards match.' }}
      </p>
      <template v-else-if="list">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <p class="text-sm">{{ summary }}</p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            data-testid="buy-list-copy"
            :disabled="!listText"
            @click="copyAll"
          >
            <Check v-if="copied === COPY_ALL" class="size-3.5" aria-hidden="true" />
            <ClipboardList v-else class="size-3.5" aria-hidden="true" />
            {{ copied === COPY_ALL ? 'Copied' : 'Copy list' }}
          </Button>
        </div>
        <span class="sr-only" aria-live="polite">{{ copiedAnnouncement }}</span>
        <p v-if="copyFailed === COPY_ALL" class="text-destructive -mt-2 text-xs">
          Couldn't copy the list — select it below and copy it yourself.
        </p>
        <textarea
          v-if="copyFailed === COPY_ALL"
          class="bg-muted -mt-2 h-32 w-full rounded-md p-2 font-mono text-xs"
          readonly
          :value="listText"
          aria-label="Card list to copy"
          data-testid="buy-list-copy-text"
        />
        <p v-if="truncatedNote" class="text-warning flex gap-2 text-sm" aria-live="polite">
          <TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <span>{{ truncatedNote }}</span>
        </p>

        <ul class="divide-border divide-y">
          <li
            v-for="option in storeOptions"
            :key="option.name"
            class="flex flex-wrap items-center justify-between gap-3 py-3"
          >
            <div class="min-w-0 flex-1">
              <p class="font-medium">
                {{ option.name }}
                <span class="text-muted-foreground text-xs font-normal">· {{ option.region }}</span>
              </p>
              <p class="text-muted-foreground text-xs">{{ option.note }}</p>
              <p v-if="copyFailed === option.name" class="text-destructive mt-1 text-xs">
                Couldn't copy the list — select it below and copy it yourself.
                <button type="button" class="underline" @click="shownList = option.name">
                  Show list
                </button>
              </p>
              <textarea
                v-if="option.kind === 'paste' && shownList === option.name"
                class="bg-muted mt-2 h-32 w-full rounded-md p-2 font-mono text-xs"
                readonly
                :value="option.list"
                aria-label="Card list to paste"
              />
            </div>
            <Button
              v-if="option.kind === 'link'"
              as="a"
              :href="option.href"
              target="_blank"
              rel="noopener noreferrer"
              size="sm"
            >
              Open {{ option.name }}
              <ExternalLink class="size-3.5" aria-hidden="true" />
            </Button>
            <Button v-else type="button" size="sm" @click="pasteAndOpen(option)">
              <Check v-if="copied === option.name" class="size-3.5" aria-hidden="true" />
              <Copy v-else class="size-3.5" aria-hidden="true" />
              {{ copied === option.name ? 'Copied — opening' : `Copy list & open ${option.name}` }}
            </Button>
          </li>
        </ul>
      </template>
    </DialogContent>
  </Dialog>
</template>
