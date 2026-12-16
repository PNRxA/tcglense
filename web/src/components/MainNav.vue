<script setup lang="ts">
import { RouterLink, useRouter, type RouteLocationRaw } from 'vue-router'
import {
  NavigationMenu,
  NavigationMenuContent,
  NavigationMenuItem,
  NavigationMenuLink,
  NavigationMenuList,
  NavigationMenuTrigger,
  navigationMenuTriggerStyle,
} from '@/components/ui/navigation-menu'
import ToolStageChip from '@/components/tools/ToolStageChip.vue'
import { useNav } from '@/composables/useNav'
import { groupWarmTargets } from '@/lib/nav'
import { prefetchRouteChunks } from '@/lib/prefetch'

// The top-bar primary nav: "Browse" (the published catalog), "Your library" (your own
// collection, decks and wish list), "Tools" (the play aids) and a bare "API" link.
//
// Nothing about the information architecture is written here: `useNav()` resolves the
// registry in `lib/nav.ts` over the cached games query, and this file iterates whatever
// it returns. That is the point of the registry — three surfaces used to spell the same
// tree out by hand, which is exactly how Decks and the Keyword glossary each reached one
// nav and not the others. So the template branches on a root's *shape* (`kind`, and how
// many groups it has), never on a root's id: another menu, or a second group in one,
// renders correctly with no edit here.
//
// All roots live under ONE NavigationMenu / NavigationMenuList on purpose: reka-ui
// computes the swipe direction (data-motion=from-start/from-end) only between siblings
// in that same menu, so moving across triggers still animates directionally. The menu
// runs `viewport=false`, though: the default shared viewport renders every panel in one
// box pinned to the menu's left edge, which reads as the dropdown being stuck under the
// first trigger — without it each NavigationMenuContent positions itself under its own
// trigger (the item is `relative`, the content `top-full`), like UserMenu already does.
//
// Your library is shown to everyone; a signed-out visitor who opens
// one is prompted to sign in / sign up on that page (the registry's `auth` flag mirrors
// the router, it is not a visibility switch).
const { roots } = useNav()

/** A game heading's id. A game is named once per menu group, so root + group + game is unique
 * across every panel (and `nav-` keeps it apart from the drawer's `mnav-` ids). */
const headingId = (rootId: string, groupId: string, gameId: string) =>
  `nav-${rootId}-${groupId}-${gameId}`

// A multi-group column heading is small caps, so it reads as a tier above the game headings
// (plain muted labels) beneath it.
const groupHeadingClass =
  'text-muted-foreground px-2 pb-1 text-xs font-medium tracking-wide uppercase'

// Prefetch the target route's JS chunk on hover/focus so the click lands on an
// already-loaded view (see lib/prefetch.ts — chunks only, never data/images).
const router = useRouter()
const warm = (to: RouteLocationRaw) => prefetchRouteChunks(router, to)

// A dropdown opens 300ms–1s before the click that follows: warm the whole panel's
// chunks then, since those links only exist in the DOM while open.
// reka emits the opening item's `value` (empty string on close), which is why each menu
// item carries `:value="root.id"`.
//
// The list is *derived* — `groupWarmTargets` flattens the very same resolved tree the
// panel below renders — so a destination added to the registry is warmed without anyone
// remembering to add it here, and the warm list cannot drift from the rendered links.
// That is what replaced the hand-written per-section if/else chain; deliberately not a
// single path string lives in this block. Per-game links mostly map to the same view
// chunk, so iterating games costs nothing extra (import() dedupes).
function warmRoot(value: string) {
  const root = roots.value.find((entry) => entry.kind === 'menu' && entry.id === value)
  if (root?.kind !== 'menu') return
  for (const group of root.groups) {
    for (const to of groupWarmTargets(group)) warm(to)
  }
}
</script>

<template>
  <NavigationMenu :viewport="false" @update:model-value="warmRoot">
    <NavigationMenuList>
      <template v-for="root in roots" :key="root.kind === 'link' ? root.item.id : root.id">
        <!-- A menu root: a trigger plus a panel of one column per group. -->
        <NavigationMenuItem v-if="root.kind === 'menu'" :value="root.id">
          <NavigationMenuTrigger>
            <component :is="root.icon" class="mr-1.5 size-4" aria-hidden="true" />
            {{ root.label }}
          </NavigationMenuTrigger>
          <!-- Force a floating dropdown at every width the nav shows. The shared
               NavigationMenuContent only turns `absolute md:w-auto` at the md breakpoint;
               this explicit override ties the floating to MainNav's own gate (lg) rather
               than the primitive's, keeping the panel floating from the moment it appears —
               without it a statically laid-out panel's z-50 goes inert and it slips under
               page content like the sealed-product image (issue #259). Same override
               UserMenu already carries — MainNav dropdowns are left-aligned, so no end-0. -->
          <NavigationMenuContent class="absolute top-full w-auto">
            <!-- Columns come from the group count, never from the root's id. Every menu is
                 one group today, so each renders as a single-column dropdown. Rows are one
                 tier — icon + label — so w-56 is room for the longest of them ("Preconstructed
                 decks", "Play online" + its chip) and the "Magic: The Gathering" heading
                 without wrapping. A multi-group menu would get a two-column panel: 29rem is
                 two such columns plus the gap, which under an early trigger ends well short
                 of the 1024px lg viewport where MainNav first appears. -->
            <div
              class="grid gap-x-4"
              :class="root.groups.length > 1 ? 'w-[29rem] grid-cols-2' : 'w-56 grid-cols-1'"
            >
              <div
                v-for="{ group, sections, standalone } in root.groups"
                :key="group.id"
                data-nav-group
                class="flex flex-col"
              >
                <!-- A single-group menu needs no column heading: its trigger already names
                     it, and "Tools › Tools › Tools" was the result of rendering one anyway. -->
                <p v-if="root.groups.length > 1" :class="groupHeadingClass">
                  {{ group.label }}
                </p>
                <!-- One section per game: the game is named once, as a plain label (there is
                     no per-game hub to link it to), and its rows are a list labelled by it.
                     Rows sit flush — a divider per row would be noise in a list this short —
                     and only a section boundary gets one. -->
                <div
                  v-for="(section, index) in sections"
                  :key="section.game.id"
                  :class="index > 0 ? 'mt-1 border-t pt-1' : undefined"
                >
                  <p
                    :id="headingId(root.id, group.id, section.game.id)"
                    class="text-muted-foreground px-2 pt-1 pb-0.5 text-xs font-medium"
                  >
                    {{ section.game.name }}
                  </p>
                  <ul :aria-labelledby="headingId(root.id, group.id, section.game.id)">
                    <li v-for="link in section.links" :key="link.to">
                      <!-- Override on the wrapper so cn()/tailwind-merge resolves the
                           flex-col→flex-row + gap conflict deterministically (not via CSS
                           order). `kind: 'index'` is the "…and the rest" row (a game's own
                           tools page), muted so it reads as a footnote to the rows above it
                           rather than a peer of them. -->
                      <NavigationMenuLink as-child class="flex-row items-center gap-2 py-1.5">
                        <RouterLink
                          :to="link.to"
                          :class="link.kind === 'index' ? 'text-muted-foreground' : undefined"
                          @pointerenter="warm(link.to)"
                          @focusin="warm(link.to)"
                        >
                          <component :is="link.icon" v-if="link.icon" aria-hidden="true" />
                          {{ link.label }}
                          <ToolStageChip v-if="link.stage" :stage="link.stage" />
                        </RouterLink>
                      </NavigationMenuLink>
                    </li>
                  </ul>
                </div>
                <!-- The items no game expanded (Scan; every item while the games query is
                     unresolved), each linked once by its all-games landing. -->
                <ul
                  v-if="standalone.length"
                  :class="sections.length ? 'mt-1 border-t pt-1' : undefined"
                >
                  <li v-for="item in standalone" :key="item.id">
                    <NavigationMenuLink as-child class="flex-row items-center gap-2 py-1.5">
                      <RouterLink
                        :to="item.landing"
                        @pointerenter="warm(item.landing)"
                        @focusin="warm(item.landing)"
                      >
                        <component :is="item.icon" aria-hidden="true" />
                        {{ item.label }}
                      </RouterLink>
                    </NavigationMenuLink>
                  </li>
                </ul>
              </div>
            </div>
          </NavigationMenuContent>
        </NavigationMenuItem>

        <!-- A bare link root (the in-app Scalar API reference, issue #284): nothing to
             expand into, so no dropdown. NavigationMenuLink's base class is
             `flex flex-col gap-1` (built for stacked dropdown entries) and the trigger
             style doesn't override the direction, so without `flex-row` the icon stacks
             ABOVE the label and "API" sits lower than its sibling triggers. `gap-0` drops
             the leaked column gap so the icon's `mr-1.5` is the only spacing — matching
             the menu triggers exactly. -->
        <NavigationMenuItem v-else>
          <NavigationMenuLink as-child :class="[navigationMenuTriggerStyle(), 'flex-row gap-0']">
            <RouterLink
              :to="root.item.landing"
              @pointerenter="warm(root.item.landing)"
              @focusin="warm(root.item.landing)"
            >
              <component :is="root.item.icon" class="mr-1.5 size-4" aria-hidden="true" />
              {{ root.item.label }}
            </RouterLink>
          </NavigationMenuLink>
        </NavigationMenuItem>
      </template>
    </NavigationMenuList>
  </NavigationMenu>
</template>
