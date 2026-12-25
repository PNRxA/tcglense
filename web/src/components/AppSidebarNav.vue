<script setup lang="ts">
import { useId } from 'vue'
import AppSidebarLink from '@/components/AppSidebarLink.vue'
import { useNav } from '@/composables/useNav'
import { HOME_LINK, landingLink } from '@/lib/nav'

// The sidebar's nav list: AppSidebar renders it once in its column and once in the overlay that
// opens the full menu over the icon rail. Its rows are icons in a narrow container and labelled
// in a wide one (the `labelled:` variant in assets/main.css), so both forms are one markup.
//
// Nothing about the information architecture is written here: `useNav()` resolves the registry
// in `lib/nav.ts` over the cached games query and this file renders whatever it returns, so the
// template branches on a root's *shape*, never on its id. The library is shown to everyone; a
// signed-out visitor is prompted on the page itself (the registry's `auth` flag mirrors the
// router, it is not a visibility switch).
defineProps<{
  /** The container is always wide, so no row needs a tooltip to name its icon. */
  labelled?: boolean
}>()

const { roots, currentFor } = useNav()

const baseId = useId()
const headingId = (...parts: string[]) => [baseId, ...parts].join('-')

const headingClass = 'text-muted-foreground sr-only px-2.5 text-xs font-medium labelled:not-sr-only'
</script>

<template>
  <nav class="@container/nav min-h-0 overflow-y-auto overscroll-contain">
    <AppSidebarLink :labelled="labelled" :link="HOME_LINK" :current="currentFor(HOME_LINK.to)" />
    <template v-for="root in roots" :key="root.kind === 'link' ? root.item.id : root.id">
      <div v-if="root.kind === 'link'" class="mt-2 border-t pt-2">
        <AppSidebarLink
          :labelled="labelled"
          :link="landingLink(root.item)"
          :current="currentFor(root.item.landing)"
        />
      </div>
      <template v-else>
        <div
          v-for="{ group, sections, standalone } in root.groups"
          :key="group.id"
          data-nav-group
          class="mt-2 border-t pt-2 labelled:mt-4 labelled:border-t-0 labelled:pt-0"
        >
          <!-- The root names a one-group menu ("Browse", not "Catalog"); only a menu with
               several groups needs each one's own label. -->
          <p :id="headingId(group.id)" :class="[headingClass, 'labelled:mb-1']">
            {{ root.groups.length > 1 ? group.label : root.label }}
          </p>
          <!-- One list per game. The game is named only when there is more than one to tell
               apart: over a single game's rows it would repeat the same words three times. -->
          <template v-for="(section, index) in sections" :key="section.game.id">
            <p
              v-if="sections.length > 1"
              :id="headingId(group.id, section.game.id)"
              :class="[headingClass, 'labelled:pb-1', index > 0 ? 'labelled:pt-2' : undefined]"
            >
              {{ section.game.name }}
            </p>
            <ul
              :aria-labelledby="
                sections.length > 1
                  ? `${headingId(group.id)} ${headingId(group.id, section.game.id)}`
                  : headingId(group.id)
              "
              :class="
                index > 0
                  ? 'mt-2 border-t pt-2 labelled:mt-0 labelled:border-t-0 labelled:pt-0'
                  : undefined
              "
            >
              <li v-for="link in section.links" :key="link.to">
                <AppSidebarLink
                  :labelled="labelled"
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
              <AppSidebarLink
                :labelled="labelled"
                :link="landingLink(item)"
                :current="currentFor(item.landing)"
              />
            </li>
          </ul>
        </div>
      </template>
    </template>
  </nav>
</template>
