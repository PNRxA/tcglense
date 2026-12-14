import { onScopeDispose, type Ref } from 'vue'

/**
 * The play table's small DOM questions — the media queries it follows and what a keystroke was
 * aimed at. Kept apart from the table's engine (`composables/usePlayTable`) so the engine reads
 * as verbs and gestures rather than as browser plumbing.
 */

/**
 * Keep `target` in step with a media query.
 *
 * `matchMedia` rather than a resize listener: the browser already knows the answer and tells us
 * when it changes, which is one subscription instead of a handler that runs on every pixel of a
 * drag-resize. Guarded on both sides because jsdom has no real media engine.
 */
export function watchMedia(query: string, target: Ref<boolean>): void {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return
  let list: MediaQueryList
  try {
    list = window.matchMedia(query)
  } catch {
    return
  }
  target.value = list.matches
  const onChange = (event: MediaQueryListEvent) => {
    target.value = event.matches
  }
  list.addEventListener?.('change', onChange)
  onScopeDispose(() => list.removeEventListener?.('change', onChange))
}

/**
 * True for an element that Space/Enter already means something to — a button, a link, a menu
 * entry. Those two keys pass the turn, and a player whose focus is on "Draw" pressing Enter
 * means *draw*, not *draw and then hand the turn over*. The letter shortcuts have no such
 * clash, so they are not gated on this — a card is a button, and `T` on a focused card has to
 * keep working.
 */
export function isActivatableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  return target.closest('a[href],button,summary,[role="menuitem"],[role="menuitemradio"]') !== null
}

/** True for a keystroke aimed at a text field — chat must never eat a shortcut key. */
export function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  if (target.isContentEditable) return true
  const tag = target.tagName
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT'
}

/**
 * True while something modal owns the screen: a dialog (the zone viewer, the token and attach
 * dialogs, the concede confirm), the log sheet, or an open card/table menu.
 *
 * Single-letter shortcuts act on whatever the pointer last touched, which is exactly the wrong
 * thing to do while a player is reading their library or picking a token: moving the pointer
 * across an open dialog leaves `hoveredId` on a card behind it, so `S` would shuffle the very
 * library they are in the middle of searching. Keys that belong to an overlay (Escape, arrows,
 * Enter on a menu item) are the overlay's own, and reka handles them.
 *
 * The preview is the one exception, and carries `data-play-preview` to say so: it is a picture
 * that follows the pointer around the table rather than something that takes the screen, and
 * gating shortcuts on a hover would turn every shortcut off whenever a card is under the
 * pointer — which is to say, always.
 */
export function overlayOpen(): boolean {
  if (typeof document === 'undefined') return false
  return (
    document.querySelector(
      '[role="dialog"]:not([data-play-preview]),[role="alertdialog"],[role="menu"]',
    ) !== null
  )
}
