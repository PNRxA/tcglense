import { ref, watch, type Ref } from 'vue'
import type { CaptureOutcome } from '@/composables/useScanSession'

// Hands-free scanning: capture each new card once it is held steady, without a tap. The camera
// engine says when (`ready`: a steady lock on a card not captured yet); this only decides
// whether it may, and never tries twice for one signal — `ready` has to drop and come back, so
// a card that was rejected or not recognised waits to be moved or re-shown instead of being
// scanned in a loop.

/** What the page's capture came to: the session's outcome, or null when the camera refused the
 * frame (clipped, moving). */
export type CaptureResult = CaptureOutcome | null

export interface AutoCaptureOptions {
  /** The user's hands-free preference. */
  enabled: Ref<boolean>
  /** A steady card the camera hasn't captured yet. */
  ready: Ref<boolean>
  /** Everything a tap on Scan would need (camera live, card seen, nothing in flight). */
  captureEnabled: Ref<boolean>
  /** Something on the page is waiting for the user: a failed save, a question, a scanner that
   * can't work. A tap may still scan; this must not. */
  blocked: Ref<boolean>
  /** A card is on screen in the review panel. */
  hasMatch: Ref<boolean>
  /** A card is in view at all. */
  cardDetected: Ref<boolean>
  capture: () => Promise<CaptureResult>
}

export function useAutoCapture(options: AutoCaptureOptions) {
  const { enabled, ready, captureEnabled, blocked, hasMatch, cardDetected } = options
  let armed = true
  let running = false
  // The card now in view was read but not taken in — the previous card's save refused to land, or
  // the read was too doubtful to act on over it — and the camera counts it as captured. Take it again once the user has dealt with
  // the previous one (the panel is clear), as long as it never left the view.
  const retake = ref(false)
  // Why: a doubtful read is dropped once the user has dealt with it some other way.
  let doubtful = false

  // Sync: a drop and return inside one flush is still a new signal.
  watch(
    ready,
    (now) => {
      if (!now) armed = true
    },
    { flush: 'sync' },
  )

  async function run() {
    if (!enabled.value || running || blocked.value || !captureEnabled.value) return
    if (ready.value && armed) armed = false
    else if (!retake.value || hasMatch.value) return
    retake.value = false
    running = true
    let result: CaptureResult = null
    try {
      result = await options.capture()
    } finally {
      running = false
    }
    doubtful = result === 'unsure'
    // Only behind a card on screen: with nothing to wait for, it would run again at once.
    retake.value = (doubtful || result === 'busy') && hasMatch.value && cardDetected.value
    // Whatever changed while the capture ran was ignored above.
    void run()
  }

  watch(cardDetected, (seen) => {
    if (!seen) retake.value = false
  })
  // Unblocked with the same card still on screen: the user counted or waved off the doubtful
  // read there, so taking it again later would count it twice.
  watch([blocked, hasMatch], ([isBlocked, has]) => {
    if (doubtful && !isBlocked && has) retake.value = false
  })
  watch([enabled, ready, captureEnabled, blocked, hasMatch, retake], () => void run(), {
    immediate: true,
  })

  /** The user scanned by hand, which takes over whatever was waiting to be taken again. */
  function forget() {
    retake.value = false
  }

  return { forget }
}
