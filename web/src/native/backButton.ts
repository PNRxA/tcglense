import { App } from '@capacitor/app'
import type { Router } from 'vue-router'

// Android's back button and gesture (iOS never sends the event).

export type BackAction = 'close-overlay' | 'back' | 'home' | 'minimize'

export function decideBack(state: {
  overlayOpen: boolean
  /** The open overlay is the card/product modal, which is a history entry of its own. */
  overlayInUrl: boolean
  hasHistory: boolean
  path: string
}): BackAction {
  // Closing that modal pushes, so Escape here would leave the modal one step back, forever.
  if (state.overlayOpen && !(state.overlayInUrl && state.hasHistory)) return 'close-overlay'
  if (state.hasHistory) return 'back'
  return state.path === '/' ? 'minimize' : 'home'
}

// The play table's enlarged card: hand-written, so it has no `data-state`, and above any dialog
// wherever it sits in the document. The same element as a hover preview covers nothing.
const PINNED_PREVIEW = '[data-play-preview="pinned"]'
const OVERLAYS = ['dialog', 'alertdialog', 'menu', 'listbox']
  .map((role) => `[role="${role}"][data-state="open"]`)
  .concat(PINNED_PREVIEW)
  .join(',')

/** Send Escape to an overlay. Answers whether the overlay itself ignored it: still open, though
 * nothing inside it (an open suggestion list, say) took the key for itself. */
async function escapeIgnoredBy(overlay: Element): Promise<boolean> {
  const event = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })
  let takenInside = false
  const onKeydown = () => {
    takenInside = event.defaultPrevented
  }
  overlay.addEventListener('keydown', onKeydown, { once: true })
  // Not from the focused element for the preview: focus may be in the chat box, where the table
  // ignores keys.
  const target = overlay.matches(PINNED_PREVIEW) ? overlay : document.activeElement
  ;(target ?? document.body).dispatchEvent(event)
  overlay.removeEventListener('keydown', onKeydown)
  // Closing shows up once Vue has rendered it.
  await new Promise((resolve) => setTimeout(resolve))
  return !takenInside && overlay.isConnected && overlay.matches(OVERLAYS)
}

export function installBackButton(router: Router): void {
  // An overlay that keeps ignoring Escape (a dialog busy saving) must not trap the button: the
  // first time nothing happens, the second leaves the page.
  let ignoredBy: Element | null = null

  async function onBack(): Promise<void> {
    const overlays = [...document.querySelectorAll(OVERLAYS)]
    const overlay =
      overlays.find((el) => el.matches(PINNED_PREVIEW)) ?? overlays[overlays.length - 1] ?? null
    const decide = (overlayOpen: boolean) => {
      const { path, query } = router.currentRoute.value
      return decideBack({
        overlayOpen,
        // vue-router's own record of a previous page; the webview's also counts pages outside it.
        hasHistory: window.history.state?.back != null,
        // A menu or dialog open on top of the modal still closes first.
        overlayInUrl: overlays.length === 1 && Boolean(query.card || query.product),
        path,
      })
    }

    let action = decide(overlay !== null)
    if (overlay && action === 'close-overlay') {
      const before = ignoredBy
      ignoredBy = (await escapeIgnoredBy(overlay)) ? overlay : null
      if (!ignoredBy || ignoredBy !== before) return
      action = decide(false)
    }
    ignoredBy = null
    if (action === 'back') router.back()
    else if (action === 'home') void router.replace('/')
    else void App.minimizeApp()
  }

  void App.addListener('backButton', () => void onBack())
}
