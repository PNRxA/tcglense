/**
 * Whether an anchor's click is a plain, unhandled left click — the one an in-app handler takes
 * over (`preventDefault` + a router/model update). Anything else (already handled, a
 * non-primary button, or a ctrl/cmd/shift/alt modifier asking for a new tab/window/download)
 * is left to the browser so the real `href` still opens. Middle clicks fire `auxclick`, not
 * `click`, in current browsers; the `button` check covers the ones that don't.
 */
export function isPlainLeftClick(event: MouseEvent): boolean {
  if (event.defaultPrevented) return false
  if (event.button !== 0) return false
  return !(event.metaKey || event.ctrlKey || event.shiftKey || event.altKey)
}
