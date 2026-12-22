import { computed, ref, watch, type Ref } from 'vue'
import type { CaptureOutcome } from '@/composables/useScanSession'

// Hands-free scanning: capture each new card once it is held steady, without a tap. The camera
// engine says when (`ready`: a steady lock on a card not captured yet); this only decides
// whether it may, and never tries twice for one signal — `ready` has to drop and come back, so
// a card that was rejected or not recognised waits to be moved or re-shown instead of being
// scanned in a loop.
//
// The camera counts a card as captured even when the session didn't take the read in. Such a card
// is *owed* (the session's word, and it ends when the user counts the card some other way). The
// only way it is tried again is to give it back to the camera (`release`), which offers it like
// a new card, so every rule above still holds:
// - the panel was busy for a moment: at once, since nothing can capture until it settles;
// - it waits on the card on screen (a save that failed, a doubtful read): once that card is
//   finished — not merely corrected, which would only repeat the refusal — if it is still there.

/** What the page's capture came to: the session's outcome, or null when the camera refused the
 * frame (clipped, moving) and so consumed nothing. */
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
  /** The card last captured hasn't left the view. */
  capturedInView: Readonly<Ref<boolean>>
  /** That card was new and its read was not taken in, nor has the user counted it since. */
  owed: Readonly<Ref<boolean>>
  capture: () => Promise<CaptureResult>
  /** Give the captured card back to the camera as one not captured yet. */
  release: () => void
}

export function useAutoCapture(options: AutoCaptureOptions) {
  const { enabled, ready, captureEnabled, blocked, hasMatch, capturedInView, owed } = options
  let armed = true
  let running = false
  const waiting = ref(false)
  /** The card in view is owed and waits for the one on screen to be finished. */
  const held = computed(() => waiting.value && owed.value && capturedInView.value)

  /** Note what a capture came to, the user's own included. */
  function record(result: CaptureResult) {
    // Nothing new was learnt about the card in view, so it waits on if it was waiting.
    if (result === null || result === 'unmatched') return
    // Already gone, it can't be waiting — and the next card captured must not inherit the wait.
    waiting.value = (result === 'refused' || result === 'unsure') && capturedInView.value
    if (result === 'busy' && owed.value) options.release()
  }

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
    if (!ready.value || !armed) return
    armed = false
    running = true
    try {
      record(await options.capture())
    } finally {
      running = false
    }
    // Whatever changed while the capture ran was ignored above.
    void run()
  }

  // Once it left the view the wait is over, whatever the camera captures next.
  watch(capturedInView, (inView) => {
    if (!inView) waiting.value = false
  })
  watch([held, hasMatch], ([isHeld, has]) => {
    if (!isHeld || has) return
    waiting.value = false
    options.release()
  })
  watch([enabled, ready, captureEnabled, blocked, hasMatch], () => void run(), { immediate: true })

  return { held, record }
}
