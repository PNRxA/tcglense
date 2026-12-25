import { ref, watch } from 'vue'
import { useRoute } from 'vue-router'

/**
 * The open state of a navigation Sheet (the phone's drawer, the rail's full menu), closed
 * whenever a destination is chosen in it. Put `onNavClick` on the element holding the links.
 */
export function useNavDrawer() {
  const open = ref(false)

  // The Sheet (a dialog), unlike a DropdownMenu, does NOT auto-close when a link inside it
  // is activated. One delegated handler closes on any left-click/Enter of an anchor —
  // including a tap on the already-active route, where no navigation fires and a route
  // watcher alone would leave the drawer stuck open. Middle-click fires auxclick, not
  // click, so open-in-new-tab correctly leaves the drawer open.
  function onNavClick(e: MouseEvent) {
    if ((e.target as HTMLElement).closest('a')) open.value = false
  }

  // Belt-and-braces: programmatic navigations while the drawer is open.
  const route = useRoute()
  watch(
    () => route.fullPath,
    () => {
      open.value = false
    },
  )

  return { open, onNavClick }
}
