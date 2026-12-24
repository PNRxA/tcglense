<script setup lang="ts">
import { useId } from 'vue'
import AppSidebarLink from '@/components/AppSidebarLink.vue'
import { useNav } from '@/composables/useNav'
import { HOME_LINK, landingLink } from '@/lib/nav'

// The primary nav from md up: the whole registry, always visible — labelled at lg, an icon rail
// between md and lg. Phones get AppTabBar and its drawer instead.
//
// Nothing about the information architecture is written here: `useNav()` resolves the registry
// in `lib/nav.ts` over the cached games query and this file renders whatever it returns, so the
// template branches on a root's *shape*, never on its id. The library is shown to everyone; a
// signed-out visitor is prompted on the page itself (the registry's `auth` flag mirrors the
// router, it is not a visibility switch).
const { roots, currentFor } = useNav()

const baseId = useId()
const headingId = (...parts: string[]) => [baseId, ...parts].join('-')

const headingClass = 'text-muted-foreground sr-only px-2.5 text-xs font-medium lg:not-sr-only'
</script>

<template>
  <!-- The column stretches to the page's full height so its border does too; the list inside is
       what sticks. `max-h`, not `h`: a full-height box under a top bar that scrolls away would
       make every short page scroll by the bar's height. -->
  <div class="bg-sidebar text-sidebar-foreground hidden w-16 shrink-0 border-r md:block lg:w-58">
    <nav
      aria-label="Main navigation"
      class="sticky top-0 max-h-dvh overflow-y-auto overscroll-contain px-3 py-4"
    >
      <AppSidebarLink :link="HOME_LINK" :current="currentFor(HOME_LINK.to)" />
      <template v-for="root in roots" :key="root.kind === 'link' ? root.item.id : root.id">
        <div v-if="root.kind === 'link'" class="mt-2 border-t pt-2">
          <AppSidebarLink :link="landingLink(root.item)" :current="currentFor(root.item.landing)" />
        </div>
        <template v-else>
          <div
            v-for="{ group, sections, standalone } in root.groups"
            :key="group.id"
            data-nav-group
            class="mt-2 border-t pt-2 lg:mt-4 lg:border-t-0 lg:pt-0"
          >
            <!-- The root names a one-group menu ("Browse", not "Catalog"); only a menu with
                 several groups needs each one's own label. -->
            <p :id="headingId(group.id)" :class="[headingClass, 'lg:mb-1']">
              {{ root.groups.length > 1 ? group.label : root.label }}
            </p>
            <!-- One list per game. The game is named only when there is more than one to tell
                 apart: over a single game's rows it would repeat the same words three times. -->
            <template v-for="(section, index) in sections" :key="section.game.id">
              <p
                v-if="sections.length > 1"
                :id="headingId(group.id, section.game.id)"
                :class="[headingClass, 'lg:pb-1', index > 0 ? 'lg:pt-2' : undefined]"
              >
                {{ section.game.name }}
              </p>
              <ul
                :aria-labelledby="
                  sections.length > 1
                    ? `${headingId(group.id)} ${headingId(group.id, section.game.id)}`
                    : headingId(group.id)
                "
                :class="index > 0 ? 'mt-2 border-t pt-2 lg:mt-0 lg:border-t-0 lg:pt-0' : undefined"
              >
                <li v-for="link in section.links" :key="link.to">
                  <AppSidebarLink
                    :link="link"
                    :current="currentFor(link.to)"
                    :game-name="sections.length > 1 ? section.game.name : undefined"
                  />
                </li>
              </ul>
            </template>
            <!-- The items no game expanded (Scan; every item while the games query is
                 unresolved), each linked once by its all-games landing. -->
            <ul v-if="standalone.length" :aria-labelledby="headingId(group.id)">
              <li v-for="item in standalone" :key="item.id">
                <AppSidebarLink :link="landingLink(item)" :current="currentFor(item.landing)" />
              </li>
            </ul>
          </div>
        </template>
      </template>
    </nav>
  </div>
</template>
