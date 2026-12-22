import { computed, ref, watch, type Ref } from 'vue'
import type { useCardScanner } from '@/composables/useCardScanner'
import type { useScanSession } from '@/composables/useScanSession'
import { useAutoCapture, type CaptureResult } from '@/composables/scan/useAutoCapture'

// The scan page's capture loop: take a capture off the camera — tapped, or by itself hands-free —
// give it to the session, tell the user how it went, and hand back to the camera a card whose
// read the session didn't take in.

/** Most a leave waits for a capture. */
const LEAVE_WAIT_MS = 5_000

export interface ScanLoopOptions {
  scanner: Pick<
    ReturnType<typeof useCardScanner>,
    'status' | 'detectedQuad' | 'autoReady' | 'capturedInView' | 'capture' | 'release'
  >
  session: Pick<
    ReturnType<typeof useScanSession>,
    | 'match'
    | 'uncertain'
    | 'commitProblem'
    | 'ownedError'
    | 'scanProblem'
    | 'advanceReady'
    | 'resolving'
    | 'readOwed'
    | 'handleCapture'
  >
  handsFree: Ref<boolean>
  /** The session is saving, matching or undoing. */
  locked: Readonly<Ref<boolean>>
  /** The page is stopping the scan. */
  stopping: Readonly<Ref<boolean>>
  /** A new card is on screen to review. */
  onNewMatch: () => void
}

export function useScanLoop(input: ScanLoopOptions) {
  const { handsFree } = input
  const { status, detectedQuad, autoReady, capturedInView, capture, release } = input.scanner
  const { match, uncertain, commitProblem, ownedError, scanProblem } = input.session
  const { advanceReady, resolving, readOwed, handleCapture } = input.session

  const reading = ref(false)
  const captureRejected = ref(false)
  const cardDetected = computed(() => detectedQuad.value !== null)
  const processing = computed(() => reading.value || input.locked.value || input.stopping.value)
  const captureEnabled = computed(
    () => status.value === 'ready' && cardDetected.value && advanceReady.value && !processing.value,
  )

  watch([status, cardDetected], ([nextStatus, hasCard]) => {
    if (captureRejected.value && (nextStatus !== 'ready' || hasCard)) {
      captureRejected.value = false
    }
  })

  async function captureNow(auto = false): Promise<CaptureResult> {
    if (!captureEnabled.value) return null
    reading.value = true
    captureRejected.value = false
    try {
      const captured = await capture()
      if (!captured) {
        captureRejected.value = true
        return null
      }
      let outcome = await handleCapture(captured, { auto, canRetake: auto })
      if (outcome === 'unsure') {
        // One more look at the same card may settle it; if it moved on, the first read stands and
        // the next card is left for its own capture.
        const again = await capture({ sameCardOnly: true })
        outcome = await handleCapture(again ?? captured, { auto })
      }
      // A short buzz says "got it" to someone watching the cards, not the screen; a double one
      // says "look".
      if (outcome === 'unsure' || (outcome === 'matched' && uncertain.value)) {
        navigator.vibrate?.([60, 80, 60])
      } else if (outcome === 'matched' || outcome === 'copy') navigator.vibrate?.(40)
      // Only a new card swaps in a panel to review; any other outcome leaves it unchanged.
      if (outcome === 'matched') input.onNewMatch()
      return outcome
    } finally {
      reading.value = false
    }
  }

  const autoCapture = useAutoCapture({
    enabled: handsFree,
    ready: autoReady,
    captureEnabled,
    blocked: computed(
      () =>
        // With no card on screen it is an old failure (an undo) with nothing left to protect.
        (commitProblem.value !== null && match.value !== null) ||
        ownedError.value ||
        uncertain.value ||
        scanProblem.value === 'unavailable' ||
        scanProblem.value === 'uncertain',
    ),
    hasMatch: computed(() => match.value !== null),
    capturedInView,
    owed: readOwed,
    capture: () => captureNow(true),
    release,
  })

  async function scanByHand() {
    autoCapture.record(await captureNow())
  }

  /** Wait for a capture in flight: its card is saved by the same leave, and hands-free captures
   * start on their own, so refusing the navigation would look like a dead link. Bounded, because
   * on a dying connection it would look like one too. */
  function captureSettled(): Promise<void> {
    const busy = () => reading.value || resolving.value
    if (!busy()) return Promise.resolve()
    return new Promise((resolve) => {
      const done = () => {
        window.clearTimeout(timer)
        unwatch()
        resolve()
      }
      const timer = window.setTimeout(done, LEAVE_WAIT_MS)
      const unwatch = watch([reading, resolving], () => {
        if (!busy()) done()
      })
    })
  }

  return {
    reading,
    captureRejected,
    processing,
    captureEnabled,
    held: autoCapture.held,
    scanByHand,
    captureSettled,
  }
}
