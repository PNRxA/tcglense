<script setup lang="ts">
import { computed, nextTick, ref, useTemplateRef, watch } from 'vue'
import { Search, X } from '@lucide/vue'
import { RouterLink, useRoute } from 'vue-router'
import CurrencyMenu from '@/components/CurrencyMenu.vue'
import ThemeToggle from '@/components/ThemeToggle.vue'
import UserMenu from '@/components/UserMenu.vue'
import UniversalSearchBox from '@/components/search/UniversalSearchBox.vue'
import { Button } from '@/components/ui/button'
import { useGamesQuery } from '@/composables/useCatalog'

// The site's top bar: wordmark, universal search, display and account controls. It scrolls away
// with the page (never sticky), so a view's own `sticky top-*` offsets stay measured from the
// viewport's top edge.
//
// The search reads the games registry the nav has already loaded and asks nothing itself until
// a term is typed. The homepage carries its own, larger box, so the bar's stays out of it there.
const route = useRoute()
const gamesQuery = useGamesQuery()
const games = computed(() => gamesQuery.data.value?.data ?? [])
const showSearch = computed(() => route.path !== '/')

// Below md the box doesn't fit beside the controls, so a button unfolds it as a second row. One
// mounted box at every width: only its placement changes.
const expanded = ref(false)
const searchRow = useTemplateRef('searchRow')
async function toggleSearch() {
  expanded.value = !expanded.value
  if (!expanded.value) return
  await nextTick()
  searchRow.value?.querySelector('input')?.focus()
}
watch(
  () => route.path,
  () => {
    expanded.value = false
  },
)
</script>

<template>
  <header class="pt-safe-0 border-b">
    <div class="px-safe-4 flex min-h-14 flex-wrap items-center gap-x-2 md:gap-x-4">
      <!-- The wordmark's column is the sidebar's width, so the search starts on the page's own
           left edge. -->
      <RouterLink
        to="/"
        class="font-heading shrink-0 text-lg font-bold tracking-tight whitespace-nowrap lg:w-54"
        >TCG<span class="text-primary">Lense</span></RouterLink
      >
      <div
        v-if="showSearch"
        id="site-search"
        ref="searchRow"
        role="search"
        class="order-last basis-full pb-3 md:order-none md:block md:max-w-140 md:min-w-0 md:flex-1 md:basis-0 md:pb-0"
        :class="expanded ? 'block' : 'hidden'"
      >
        <UniversalSearchBox :games="games" compact />
      </div>
      <div class="ml-auto flex shrink-0 items-center sm:gap-1">
        <Button
          v-if="showSearch"
          variant="ghost"
          size="icon"
          class="size-11 md:hidden"
          :aria-label="expanded ? 'Close search' : 'Search'"
          :aria-expanded="expanded"
          aria-controls="site-search"
          @click="toggleSearch"
        >
          <X v-if="expanded" />
          <Search v-else />
        </Button>
        <ThemeToggle />
        <CurrencyMenu />
        <UserMenu />
      </div>
    </div>
  </header>
</template>
