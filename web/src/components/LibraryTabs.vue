<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink, useRoute } from 'vue-router'
import { useNav } from '@/composables/useNav'
import { landingTabs } from '@/lib/nav'

// The phone's library sub-tabs (Collection / Decks / Binders / Wish list). The tab bar has one
// "Library" entry for all four, so on their landing pages — and only there: a deeper page has
// its breadcrumbs — this strip moves between them. Mounted once by the shell; it renders
// nothing on every other route. From md up the sidebar already lists all four.
const { roots, currentFor } = useNav()
const route = useRoute()

const tabs = computed(() => {
  const root = roots.value.find((entry) => entry.kind === 'menu' && entry.id === 'library')
  const group = root?.kind === 'menu' ? root.groups[0] : undefined
  return group ? landingTabs(route.path, group) : []
})
</script>

<template>
  <nav v-if="tabs.length" aria-label="Your library" class="flex border-b px-2 md:hidden">
    <RouterLink
      v-for="tab in tabs"
      :key="tab.to"
      :to="tab.to"
      :aria-current="currentFor(tab.to)"
      class="text-muted-foreground aria-[current]:border-primary aria-[current]:text-foreground focus-visible:ring-ring -mb-px flex min-h-11 min-w-0 flex-auto items-center justify-center border-b-2 border-transparent px-1 text-sm font-medium whitespace-nowrap transition-colors focus-visible:ring-2 focus-visible:outline-none focus-visible:ring-inset"
    >
      {{ tab.label }}
    </RouterLink>
  </nav>
</template>
