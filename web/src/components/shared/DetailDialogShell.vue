<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink, useRoute, useRouter, type LocationQuery } from 'vue-router'
import { ChevronLeft, ChevronRight, Expand, X } from '@lucide/vue'
import { Dialog, DialogClose, DialogContent, DialogTitle } from '@/components/ui/dialog'
import DetailOriginCrumb from '@/components/shared/DetailOriginCrumb.vue'
import { useHoldingListFreeze } from '@/composables/holdingListFreeze'
import { DETAIL_ORIGIN_KEY, parseDetailOrigin, type DetailOriginKind } from '@/lib/detailOrigin'
import type { NavStoreApi } from '@/stores/nav'

// The frame both detail modals share (issues #275, #438). Clicking an item in any browse grid
// adds `?<queryKey>=<id>` to the current URL instead of leaving the page (see CardTile's and
// ProductTile's click handlers), and the modal — mounted once in App.vue — overlays the detail
// body wherever that param appears. Driving it off the URL keeps the browser's Back button
// closing/reopening it, makes an open item shareable (a fresh load shows the modal over the
// list), and leaves the real detail page as the canonical, crawlable home the header links to.
// Clicking another item inside the modal just rewrites the param, swapping the body in place.
// The game comes from the route's `:game` param — every grid page has one; on a route without
// it the modal falls back to the query (see `game` below).
//
// CardDetailDialog and ProductDetailDialog are thin wrappers: each brings its body, its
// canonical link, its registry, and its noun. The scaffold, the pinned header, prev/next + the
// arrow keys, the escape hatches, and the close rules are identical, so they live here.
const props = defineProps<{
  // The URL query key holding the open item's id ('card' / 'product') — read to open, rewritten
  // to step, removed on close. The same key App.vue latches the lazy chunk mount on. Typed as the
  // modal-kind union so a renamed/added key is a type error here and in lib/detailModalQuery.ts,
  // which strips these keys for the full-page back link's referrer.
  queryKey: DetailOriginKind
  // This modal's item kind, lower-case ('card' / 'sealed product'). Every label is built from
  // it, so the two surfaces can't drift into half-renamed wording.
  noun: string
  // The item's canonical full page: the crawlable home the "Open full page" escape hatch links
  // to, and the href its tiles keep. `/cards/:game/cards/:id` and `/sealed/:game/:id` share no
  // shape, so each wrapper hands down its own.
  canonical: (game: string, id: string) => string
  // The registry the grids underneath publish their ordered ids into (`stores/nav.ts`).
  nav: NavStoreApi
  // Further query keys this modal owns — state scoped to the single open item (the product
  // modal's namespaced card search), so it is dropped whenever that item changes hands: on
  // stepping to a neighbour (goTo) and alongside `queryKey` on close. The tiles that swap one
  // detail surface for the other honour the same rule (see CardTile's/ProductTile's click
  // handlers).
  ownedKeys?: string[]
}>()

const route = useRoute()
const router = useRouter()

const itemId = computed(() => {
  const value = route.query[props.queryKey]
  return typeof value === 'string' && value ? value : null
})
const game = computed(() => {
  const param = route.params.game
  if (typeof param === 'string' && param) return param
  // A route without a `:game` path param (the public deck page) carries the game in the
  // query instead — see CardTile's/ProductTile's click handlers.
  const q = route.query.game
  return typeof q === 'string' && q ? q : null
})
const open = computed(() => itemId.value !== null && game.value !== null)

// This modal overlays a browse grid, and its body carries the collection/wish-list steppers.
// Editing counts in here would otherwise refetch and resort that recency-sorted grid
// underneath, so closing the modal drops the user onto a list that rearranged while it was
// covered — and the next tile tap opens the wrong card. Hold the grid still while the modal
// is open; it settles the moment it closes. A no-op on pages with no holdings grid.
useHoldingListFreeze(open)

// Every label is this one noun in a fixed frame — "Card details" / "Sealed product details",
// "Previous card" / "Previous sealed product" — so the wrappers stay honestly parallel.
const capitalizedNoun = computed(() => props.noun.charAt(0).toUpperCase() + props.noun.slice(1))

// Prev/next through the items on the page this modal opened over (issue #275). The grid the
// user clicked from registered its ordered ids in the nav store, so we just look the open item
// up to find its neighbours — no wraparound, and only within the current page (matching the
// underlying list). `index === -1` (a deep link, or an item on no on-page grid) means no nav;
// `total <= 1` (a lone item) hides it too.
const position = computed(() =>
  open.value && game.value && itemId.value
    ? props.nav.locate(game.value, itemId.value)
    : { prev: null, next: null, index: -1, total: 0 },
)
const hasNav = computed(() => position.value.index >= 0 && position.value.total > 1)

// The item this modal was opened FROM: a card opened from inside a sealed product remembers the
// product (and the reverse), and an item opened from a same-surface list — a nested pack in "What's
// in the box", a parent in "Included in", another printing — remembers the item it swapped out, via
// `?openedFrom=<kind>:<id>` (see `lib/detailOrigin.ts`, set by useDetailModalLink.open). It backs
// the "← Back to <origin>" crumb, a one-tap return to that item instead of leaning on the browser's
// Back button. The crumb shows for any remembered item that isn't the one already on screen; the
// guard suppresses only a self-referential same-surface marker (same kind AND same id) so a stray
// value never points the crumb back at the item you're already viewing.
const origin = computed(() => {
  const parsed = parseDetailOrigin(route.query[DETAIL_ORIGIN_KEY])
  if (!parsed) return null
  if (parsed.kind === props.queryKey && parsed.id === itemId.value) return null
  return parsed
})

// The per-item ownedKeys (a product modal's namespaced card search) and the per-trip origin
// marker are both scoped to the single open item, so every transition that leaves it — closing,
// stepping to a neighbour, and returning to the origin — drops the same pair. Mutates `next`.
function dropPerItemState(next: LocationQuery) {
  for (const key of props.ownedKeys ?? []) delete next[key]
  delete next[DETAIL_ORIGIN_KEY]
}

// Stepping to another item is just rewriting the id param — but with `replace`, not `push`, so
// holding an arrow key (or clicking prev/next) to flip through a page doesn't bury the list
// underneath dozens of history entries: Back still exits the modal in one press. The list keeps
// its scroll/search/page state throughout (issue #275). The keys this modal owns do NOT carry:
// they are per-item state (a card search typed for THIS product), so the neighbour starts
// fresh — the same reset a full-page product-to-product link gives, where a fresh URL drops
// `?q=`/`?sort=` (issue #448).
function goTo(id: string | null) {
  if (!id) return
  const next = { ...route.query, [props.queryKey]: id }
  // Stepping to a neighbour is a new item, so its per-item state (the card search, the "came from"
  // marker) resets — the same fresh start a full-page product-to-product link gives.
  dropPerItemState(next)
  void router.replace({ query: next })
}

// Return to the surface this modal was opened from (the "← Back to <origin>" crumb). Swaps this
// item out for the origin — set its id key, drop ours (queryKey + our per-item ownedKeys), and
// consume the marker. `push`, like a tile click, so the trip is a normal forward step Back can
// undo; the origin's own state (a product's card search) reopens fresh, matching the #448 reset a
// full-page product-to-product link gives.
function goToOrigin() {
  const target = origin.value
  if (!target) return
  const next = { ...route.query }
  delete next[props.queryKey]
  dropPerItemState(next)
  next[target.kind] = target.id
  void router.push({ query: next })
}

// Left/right arrow keys mirror the buttons. The listener sits on the dialog's OWN content (see
// the template `@keydown`), not window, so it only fires while this modal holds focus — arrows
// over a nested overlay stacked on top (the image-zoom lightbox, a quick-add popover), or over
// the page behind a closed modal, are left untouched. It still bows out while the user is typing
// in one of the modal's fields (the quantity inputs) or holding a modifier (a browser/OS
// shortcut — Cmd/Ctrl+Arrow is Back/Forward). reka's Dialog owns Escape and the focus trap;
// arrow keys are ours.
function onKeydown(event: KeyboardEvent) {
  if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return
  const target = event.target as HTMLElement | null
  if (
    target &&
    (target.isContentEditable ||
      target.tagName === 'INPUT' ||
      target.tagName === 'TEXTAREA' ||
      target.tagName === 'SELECT')
  ) {
    return
  }
  if (event.key === 'ArrowLeft' && position.value.prev) {
    event.preventDefault()
    goTo(position.value.prev)
  } else if (event.key === 'ArrowRight' && position.value.next) {
    event.preventDefault()
    goTo(position.value.next)
  }
}

// Closing (X / ESC / overlay click) drops the params this modal owns but keeps the rest of the
// URL — list state (page, search, sort, ghosts…) is untouched underneath.
function close() {
  const next = { ...route.query }
  delete next[props.queryKey]
  dropPerItemState(next)
  // Drop the game a `:game`-less route (the public deck page) carried alongside the id. This is
  // unconditional because `?game=` is never anyone else's: CardTile and ProductTile are its only
  // writers and both set it only when the route has no `:game` param, so wherever it exists it
  // is this modal's to remove — and on a route that does have the path param it isn't there to
  // begin with, making the delete a no-op.
  delete next.game
  void router.push({ query: next })
}
function onOpenChange(value: boolean) {
  if (!value) close()
}
</script>

<template>
  <Dialog :open="open" @update:open="onOpenChange">
    <!-- Top-anchored, not centred (see DialogContent's `anchor`): this body fills in over
      several independent fetches — art tags, the price chart, other printings, sealed
      products, rulings — and a centred panel re-centres on every one of them, sliding the
      left rail's steppers by half the delta. Measured, this panel does NOT drift in practice:
      per-frame sampling with those fetches held back showed 0px at both 1280x900 and 390x844,
      because the content (1656px / 2648px) exceeds `max-h-[90svh]` from the first paint and
      the panel is clamped. The anchor is kept for the cases the clamp doesn't cover — a
      sparse card on a tall window, and mobile, where a centred fixed box shifts as the URL
      bar hides or reveals — not because it was the fix for a reported mis-tap. -->
    <DialogContent
      v-if="game && itemId"
      anchor="top"
      class="bg-background max-h-[90svh] w-[min(96vw,64rem)] overflow-y-auto rounded-xl border p-5 shadow-lg sm:p-8"
      @keydown="onKeydown"
    >
      <DialogTitle class="sr-only">{{ capitalizedNoun }} details</DialogTitle>

      <!-- "← Back to <origin>" crumb, its own row above the header when you crossed here from the
           other detail surface (a card opened from inside a sealed product, or the reverse). It
           returns you to that exact item in one tap; full width so a long product name truncates
           cleanly rather than crowding the controls below. -->
      <DetailOriginCrumb
        v-if="origin"
        :game="game"
        :kind="origin.kind"
        :id="origin.id"
        class="mb-2"
        @navigate="goToOrigin"
      />

      <!-- Header row, pinned above the scrolling body: prev/next through the page's items on
           the left (issue #275), the canonical detail page + a plain close on the right. The
           left group stays present (an empty flex item) even without nav so the escape hatches
           keep their right edge. -->
      <div class="mb-4 flex items-center justify-between gap-2">
        <!-- Prev/next through the items on the page underneath — arrow keys mirror these (see
             onKeydown). Hidden when the open item isn't part of a known on-page grid (a deep
             link, or a lone item), so there's never a dead control. -->
        <div class="flex items-center gap-1">
          <template v-if="hasNav">
            <button
              type="button"
              class="text-muted-foreground hover:text-foreground hover:bg-accent inline-flex items-center justify-center rounded-md p-1.5 disabled:pointer-events-none disabled:opacity-40"
              :disabled="!position.prev"
              :aria-label="`Previous ${noun}`"
              :title="`Previous ${noun} (←)`"
              @click="goTo(position.prev)"
            >
              <ChevronLeft class="size-4" aria-hidden="true" />
            </button>
            <button
              type="button"
              class="text-muted-foreground hover:text-foreground hover:bg-accent inline-flex items-center justify-center rounded-md p-1.5 disabled:pointer-events-none disabled:opacity-40"
              :disabled="!position.next"
              :aria-label="`Next ${noun}`"
              :title="`Next ${noun} (→)`"
              @click="goTo(position.next)"
            >
              <ChevronRight class="size-4" aria-hidden="true" />
            </button>
            <span
              class="text-muted-foreground ml-1 text-xs tabular-nums"
              aria-live="polite"
              :aria-label="`${capitalizedNoun} ${position.index + 1} of ${position.total}`"
            >
              {{ position.index + 1 }} / {{ position.total }}
            </span>
          </template>
        </div>

        <div class="flex items-center gap-1">
          <RouterLink
            :to="canonical(game, itemId)"
            class="text-muted-foreground hover:text-foreground hover:bg-accent inline-flex items-center gap-1.5 rounded-md px-2 py-1.5 text-xs font-medium"
          >
            <Expand class="size-3.5" aria-hidden="true" />
            Open full page
          </RouterLink>
          <DialogClose
            class="text-muted-foreground hover:text-foreground hover:bg-accent inline-flex items-center justify-center rounded-md p-1.5"
            aria-label="Close"
          >
            <X class="size-4" aria-hidden="true" />
          </DialogClose>
        </div>
      </div>

      <!-- The wrapper's detail body. Scoped so it reads the resolved game + id from the URL
           rather than re-deriving them. -->
      <slot :game="game" :id="itemId" />
    </DialogContent>
  </Dialog>
</template>
