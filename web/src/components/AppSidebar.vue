<script setup lang="ts">
import { onBeforeUnmount, ref, useTemplateRef, watch } from 'vue'
import { PanelLeftClose, PanelLeftOpen } from '@lucide/vue'
import AppSidebarNav from '@/components/AppSidebarNav.vue'
import {
  Sheet,
  SheetClose,
  SheetContent,
  SheetDescription,
  SheetTitle,
  SheetTrigger,
} from '@/components/ui/sheet'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import { useNavDrawer } from '@/composables/useNavDrawer'

// The primary nav from md up: the whole registry, always visible — labelled at lg, an icon rail
// between md and lg, whose first button opens the labelled form over the page. It never pushes
// the page aside: views lay out by viewport breakpoints that assume the rail's width. Phones get
// AppTabBar and its drawer instead.
const { open, onNavClick } = useNavDrawer()

// The overlay starts where the rail does on screen — under the top bar, or at the viewport's top
// once that has scrolled away — so its close button lands on the button that opened it. Measured
// once: the page can't scroll behind an open dialog.
const column = useTemplateRef<HTMLElement>('column')
const top = ref(0)
watch(open, (isOpen) => {
  if (isOpen) top.value = Math.max(0, column.value?.getBoundingClientRect().top ?? 0)
})

// Only the rail has a button to open the overlay, so leaving its widths closes it. The query is
// Tailwind's md..lg.
if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
  const rail = window.matchMedia('(width >= 48rem) and (width < 64rem)')
  const onChange = (event: MediaQueryListEvent) => {
    if (!event.matches) open.value = false
  }
  rail.addEventListener('change', onChange)
  onBeforeUnmount(() => rail.removeEventListener('change', onChange))
}

// The rail's toggle and the overlay's close button: one place, one look.
const toggleRowClass = 'mx-2.5 shrink-0 border-b py-2'
const toggleClass =
  'hover:bg-sidebar-accent/60 focus-visible:ring-sidebar-ring flex h-10 w-full items-center ' +
  'gap-2.5 rounded-md px-3 text-sm font-medium transition-colors focus-visible:ring-2 ' +
  'focus-visible:outline-none focus-visible:ring-inset'
</script>

<template>
  <Sheet v-model:open="open">
    <!-- The column stretches to the page's full height so its border does too; the box inside is
         what sticks, and in it only the list scrolls, so the toggle stays in reach. `max-h`, not
         `h`: a full-height box under a top bar that scrolls away would make every short page
         scroll by the bar's height. -->
    <div
      ref="column"
      class="bg-sidebar text-sidebar-foreground hidden w-16 shrink-0 border-r md:block lg:w-58"
    >
      <div class="sticky top-0 flex max-h-dvh flex-col">
        <div :class="toggleRowClass" class="lg:hidden">
          <!-- Closing the overlay hands focus back here; after a click that shouldn't pop the
               tooltip. -->
          <Tooltip ignore-non-keyboard-focus>
            <TooltipTrigger as-child>
              <SheetTrigger as-child>
                <button
                  type="button"
                  aria-label="Open full menu"
                  :class="toggleClass"
                  class="justify-center"
                >
                  <PanelLeftOpen class="size-5 shrink-0" aria-hidden="true" />
                </button>
              </SheetTrigger>
            </TooltipTrigger>
            <TooltipContent side="right" :side-offset="6" class="lg:hidden">
              Open full menu
            </TooltipContent>
          </Tooltip>
        </div>
        <AppSidebarNav aria-label="Main navigation" class="px-3 pt-2 pb-4 lg:pt-4" />
      </div>
    </div>
    <SheetContent
      side="left"
      class="bg-sidebar text-sidebar-foreground top-(--rail-top) h-auto w-58 gap-0"
      :style="{ '--rail-top': `${top}px` }"
      :show-close-button="false"
    >
      <SheetTitle class="sr-only">Full menu</SheetTitle>
      <SheetDescription class="sr-only">Every destination, with its name</SheetDescription>
      <div :class="toggleRowClass">
        <SheetClose as-child>
          <button type="button" :class="toggleClass">
            <PanelLeftClose class="size-5 shrink-0" aria-hidden="true" />
            Close menu
          </button>
        </SheetClose>
      </div>
      <AppSidebarNav aria-label="Full menu" labelled class="px-3 pt-2 pb-4" @click="onNavClick" />
    </SheetContent>
  </Sheet>
</template>
