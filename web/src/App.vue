<script setup lang="ts">
import {
  computed,
  defineAsyncComponent,
  defineComponent,
  h,
  onMounted,
  ref,
  useTemplateRef,
  watch,
} from 'vue'
import { RouterView, useRoute, useRouter } from 'vue-router'
import AppFooter from '@/components/AppFooter.vue'
import AppHeader from '@/components/AppHeader.vue'
import AppSidebar from '@/components/AppSidebar.vue'
import AppTabBar from '@/components/AppTabBar.vue'
import LibraryTabs from '@/components/LibraryTabs.vue'
import MaintenanceMode from '@/components/MaintenanceMode.vue'
import NavigationProgressBar from '@/components/NavigationProgressBar.vue'
import { Skeleton } from '@/components/ui/skeleton'
import { loadCardDetailDialog } from '@/components/cards/detailDialogLoader'
import { loadProductDetailDialog } from '@/components/products/detailDialogLoader'
import { useAuthCacheReset } from '@/composables/useAuthCacheReset'
import { useMaintenanceMode } from '@/composables/useMaintenanceMode'
import { scheduleIdleWarm } from '@/lib/prefetch'
import { useAccentStore } from '@/stores/accent'
import { usePlayRoomStore } from '@/stores/playRoom'
import { useShellStore } from '@/stores/shell'

// Session restore happens once in the router guard (see router/index.ts).

// Wipe the per-user query cache whenever the signed-in identity changes, so one
// account never sees another's cached collection/wish list (issue #177). The key remounts the
// page and the detail modals when the account changes under them.
const { accountKey } = useAuthCacheReset()
const maintenanceMode = useMaintenanceMode()
// Instantiate the accent store at the shell so its watch keeps <html>'s data-accent
// (the design system's brand hue) in step with the account/local preference from the
// first frame — nothing in the header reads it, so no component would otherwise pull
// the store in.
useAccentStore()

const route = useRoute()
const router = useRouter()
// The play table and a life game in focus mode own the whole viewport (`fixed inset-0`), so the
// shell's bars, sidebar and footer come out of the document while one is on screen — otherwise
// the footer keeps the page scrollable underneath a table that cannot be scrolled to.
const playRoom = usePlayRoomStore()
const shell = useShellStore()
const chromeHidden = computed(
  () => (route.name === 'play-room' && playRoom.hasTable) || shell.fullViewport,
)

// Focus is moved by hand rather than by following the hash, which would push a history entry and
// go through the router's scroll handling.
const main = useTemplateRef<HTMLElement>('main')
function skipToContent() {
  main.value?.focus()
}

// Instant feedback for a click that races a chunk warm: a bare fixed backdrop with a
// card- or product-shaped skeleton. Self-contained (no reka) so it needs nothing from the
// not-yet-loaded dialog chunk.
function makeDetailDialogLoading(name: string, shapeClass: string) {
  return defineComponent({
    name,
    render: () =>
      h(
        'div',
        { class: 'fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4' },
        h(Skeleton, { class: `${shapeClass} w-[min(90vw,22rem)] rounded-xl` }),
      ),
  })
}

const CardDetailDialogLoading = makeDetailDialogLoading('CardDetailDialogLoading', 'aspect-[61/85]')
const ProductDetailDialogLoading = makeDetailDialogLoading(
  'ProductDetailDialogLoading',
  'aspect-square',
)

// Both detail modals are lazy chunks kept off the first paint of every page. Their tiles
// hover-warm them and App idle-warms them below; the loading components cover a cold click.
const CardDetailDialog = defineAsyncComponent({
  loader: loadCardDetailDialog,
  loadingComponent: CardDetailDialogLoading,
})
const ProductDetailDialog = defineAsyncComponent({
  loader: loadProductDetailDialog,
  loadingComponent: ProductDetailDialogLoading,
})

// The loadingComponent is a full-screen backdrop that Vue keeps rendering for as long as
// the wrapper is mounted while the chunk loads — it has no knowledge of its query key,
// since open/closed logic lives inside the not-yet-loaded chunk. Mount each wrapper only
// while its key is present OR its chunk has loaded: backing out before a cold chunk lands
// removes the backdrop, and reopening an already-loaded dialog never re-fetches its chunk.
function latchDialog(queryKey: 'card' | 'product', loader: () => Promise<unknown>) {
  const loaded = ref(false)
  watch(
    () => route.query[queryKey],
    (id) => {
      if (id && !loaded.value) {
        loader()
          .then(() => {
            loaded.value = true
          })
          .catch(() => {})
      }
    },
    { immediate: true },
  )
  return loaded
}

const cardDialogLoaded = latchDialog('card', loadCardDetailDialog)
const productDialogLoaded = latchDialog('product', loadProductDetailDialog)

// When the browser goes idle, warm the JS chunks for the section landings and the default
// game's per-game views, plus both detail-dialog chunks — so the first click into any
// of them is instant. Chunks only (never data/images — Scryfall guideline).
onMounted(() => {
  scheduleIdleWarm(
    router,
    [
      { name: 'cards' },
      { name: 'sealed' },
      { name: 'collection' },
      { name: 'wishlists' },
      { name: 'game', params: { game: 'mtg' } },
      { name: 'game-sealed', params: { game: 'mtg' } },
      { name: 'game-collection', params: { game: 'mtg' } },
      { name: 'game-wishlist', params: { game: 'mtg' } },
    ],
    [loadCardDetailDialog, loadProductDetailDialog],
  )
})
</script>

<template>
  <!-- overflow-x-clip (not -hidden) contains any accidental horizontal overflow WITHOUT
       turning this root into a scroll container: `overflow-x: hidden` forces the computed
       `overflow-y` to `auto`, which silently breaks every descendant `position: sticky`
       (the /docs Scalar sidebar scrolled away with the page). `clip` leaves overflow-y
       `visible`, so the page scrolls the document and sticky works.
       The bottom padding is the phone tab bar's height (0 without one), so the end of the page
       clears it. -->
  <div
    class="bg-background text-foreground flex min-h-screen flex-col overflow-x-clip pb-(--app-bottom-offset)"
  >
    <!-- Backs the status bar on a notched device, so the page doesn't scroll through the
         clock: above the sticky bars (which stop at its lower edge), below every overlay.
         Zero-height everywhere else. -->
    <div
      class="bg-background pointer-events-none fixed inset-x-0 top-0 z-40 h-(--safe-top)"
      aria-hidden="true"
    />
    <MaintenanceMode v-if="maintenanceMode" />
    <template v-else>
      <!-- First in the tab order: from md the sidebar puts every destination ahead of the page. -->
      <a
        v-if="!chromeHidden"
        href="#main-content"
        class="bg-background text-foreground focus-visible:ring-ring top-safe-2 left-safe-2 fixed z-50 rounded-md border px-4 py-2 text-sm font-medium shadow-md outline-none not-focus:sr-only focus-visible:ring-2"
        @click.prevent="skipToContent"
      >
        Skip to content
      </a>
      <!-- Top-of-page navigation progress bar, shown only when a route change runs long. -->
      <NavigationProgressBar />
      <AppHeader v-if="!chromeHidden" />
      <!-- Side insets: the header, sidebar and tab bar run to the screen's edge and pad
           themselves, so here the row clears the right edge, and the page column the left one
           only while there is no sidebar to do it. -->
      <div class="pr-safe-0 flex flex-1">
        <!-- From md the sidebar (an icon rail until lg); below it the tab bar at the end. -->
        <AppSidebar v-if="!chromeHidden" />
        <!-- min-w-0: a wide child (a table, a chart) scrolls in its own box instead of pushing
             the column wider than the space beside the sidebar. -->
        <div class="max-md:pl-safe-0 flex min-w-0 flex-1 flex-col">
          <LibraryTabs v-if="!chromeHidden" />
          <main id="main-content" ref="main" tabindex="-1" class="flex-1 outline-none">
            <RouterView :key="accountKey" />
          </main>
          <!-- Site-wide footer (data-source credits, GitHub, Terms/Privacy, WotC disclaimer).
               The flex-1 main above pins it to the viewport bottom on short pages. -->
          <AppFooter v-if="!chromeHidden" />
        </div>
      </div>
      <AppTabBar v-if="!chromeHidden" />
      <!-- URL-driven detail modals for card and sealed-product browse grids. Each remains
         mounted after its first load so reopening is instant; ProductTile/CardTile remove
         the opposite key when transitioning between the two surfaces. -->
      <CardDetailDialog v-if="route.query.card || cardDialogLoaded" :key="`card-${accountKey}`" />
      <ProductDetailDialog
        v-if="route.query.product || productDialogLoaded"
        :key="`product-${accountKey}`"
      />
    </template>
  </div>
</template>
