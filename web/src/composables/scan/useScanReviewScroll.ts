import type { Ref } from 'vue'

// Moving between the camera and the review panel on the single-column (mobile/tablet) layout,
// where the review sits below the camera and off-screen; on lg+ they are side by side and
// nothing scrolls by itself.

export function useScanReviewScroll(
  cameraSection: Ref<HTMLElement | null>,
  reviewSection: Ref<HTMLElement | null>,
  prefs: { autoScroll: Ref<boolean>; handsFree: Ref<boolean> },
) {
  function scrollIntoView(section: HTMLElement | null, focus: boolean) {
    if (!section) return
    const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches
    section.scrollIntoView({ behavior: reduceMotion ? 'auto' : 'smooth', block: 'start' })
    if (focus) section.focus({ preventScroll: true })
  }

  function autoScrolls() {
    return prefs.autoScroll.value && !window.matchMedia('(min-width: 1024px)').matches
  }

  /** The explicit "Review" tap: it also moves keyboard focus onto the results. */
  function review() {
    scrollIntoView(reviewSection.value, true)
  }

  /** A match just landed. Brings the panel into view without touching focus (stealing it each
   * scan would break the rapid "Add & scan next" rhythm; the live region announces the match).
   * Never hands-free: that would take the camera away from the next card. */
  function afterScan() {
    if (!prefs.handsFree.value) afterPick()
  }

  /** A card was picked by name below the panel, so the camera is already out of sight. */
  function afterPick() {
    if (autoScrolls()) scrollIntoView(reviewSection.value, false)
  }

  /** The review is done with: put the camera back on screen. */
  function backToCamera() {
    if (autoScrolls()) scrollIntoView(cameraSection.value, false)
  }

  return { review, afterScan, afterPick, backToCamera }
}
