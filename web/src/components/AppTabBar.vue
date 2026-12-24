<script setup lang="ts">
import { computed } from 'vue'
import { Menu } from '@lucide/vue'
import { RouterLink, useRouter } from 'vue-router'
import MobileNav from '@/components/MobileNav.vue'
import { useNav, type AriaCurrent } from '@/composables/useNav'
import { HOME_LINK, SCAN_ID, groupLinks, landingLink, type NavLink } from '@/lib/nav'
import { prefetchRouteChunks } from '@/lib/prefetch'

// The phone's primary nav: Home, Browse, Scan, Library and More, fixed to the bottom below md.
// Browse and Library open their menu's first destination and stay lit anywhere inside it; More
// opens the drawer, which lists everything. Every destination comes from the registry.
//
// `data-app-tab-bar` is what makes `--app-bottom-offset` (assets/main.css) non-zero, so
// anything else fixed to the bottom clears the bar without knowing it exists.
interface Tab extends NavLink {
  current: AriaCurrent
  prominent?: boolean
}

const { roots, active, currentFor, entryLink } = useNav()

const menuRoots = computed(() =>
  roots.value.flatMap((root) => (root.kind === 'menu' ? [root] : [])),
)
const scanItem = computed(() =>
  menuRoots.value
    .flatMap((root) => root.groups.flatMap((group) => group.standalone))
    .find((item) => item.id === SCAN_ID),
)

/** A menu root as a tab. Scan is a tab of its own, so being on it doesn't light Library too. */
function rootTab(id: string, label: string): Tab[] {
  const root = menuRoots.value.find((entry) => entry.id === id)
  const entry = entryLink(id)
  if (!root || !entry) return []
  const within = root.groups
    .flatMap(groupLinks)
    .some((link) => link.to === active.value && link.to !== scanItem.value?.landing)
  const current = currentFor(entry.to) ?? (within ? 'true' : undefined)
  return [{ label, to: entry.to, icon: root.icon, current }]
}

const tabs = computed<Tab[]>(() => [
  { ...HOME_LINK, current: currentFor(HOME_LINK.to) },
  ...rootTab('browse', 'Browse'),
  ...(scanItem.value
    ? [
        {
          ...landingLink(scanItem.value),
          label: 'Scan',
          current: currentFor(scanItem.value.landing),
          prominent: true,
        },
      ]
    : []),
  ...rootTab('library', 'Library'),
])

const router = useRouter()
const warm = (to: string) => prefetchRouteChunks(router, to)

const tabClass =
  'text-muted-foreground aria-[current]:text-primary flex min-w-0 flex-1 flex-col items-center ' +
  'justify-center gap-1 text-xs font-medium transition-colors focus-visible:outline-none ' +
  'focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset'
</script>

<template>
  <nav
    data-app-tab-bar
    aria-label="Tab bar"
    class="bg-background fixed inset-x-0 bottom-0 z-40 flex h-(--app-bottom-offset) border-t px-1 pb-[env(safe-area-inset-bottom)] md:hidden"
  >
    <RouterLink
      v-for="tab in tabs"
      :key="tab.label"
      :to="tab.to"
      :aria-current="tab.current"
      :class="tabClass"
      @pointerdown="warm(tab.to)"
      @focusin="warm(tab.to)"
    >
      <span
        class="flex items-center justify-center"
        :class="
          tab.prominent
            ? 'bg-primary text-primary-foreground h-8 w-13 rounded-xl'
            : 'h-6 w-10 rounded-xl'
        "
      >
        <component :is="tab.icon" class="size-5" aria-hidden="true" />
      </span>
      {{ tab.label }}
    </RouterLink>
    <MobileNav>
      <button type="button" :class="tabClass">
        <span class="flex h-6 items-center"><Menu class="size-5" aria-hidden="true" /></span>
        More
      </button>
    </MobileNav>
  </nav>
</template>
