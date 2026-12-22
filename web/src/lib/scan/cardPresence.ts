// "Is the card under the camera one that hasn't been captured yet, and is it being held
// still?" — the two questions behind hands-free scanning and behind telling a second scan
// of the same physical card from a scan of a new one.
//
// A capture CONSUMES the card in view. It stops being consumed when either
//  - the card was genuinely gone for a sustained moment. A detector dropout is not that:
//    on a busy background the outline can vanish while the card hasn't moved, so a tick
//    without a detection only counts as absence when the picture where the card last was
//    no longer looks like the captured card; or
//  - the picture inside the (possibly never-interrupted) outline has clearly become another
//    card for several ticks running — cards dropped one on top of the other on a pile.
// Two identical copies swapped without the first one leaving the view look the same and are
// deliberately treated as one card: missing a copy is visible, silently adding one isn't.
//
// Pure and unit-tested; the caller supplies timestamps and hashes.

import type { Quad } from './detect'
import { hamming } from './phash'
import { maxCornerDistance } from './quadTracker'

export interface CardPresenceOptions {
  /** How long (ms) the outline must hold still before the card is ready to capture. */
  steadyMs?: number
  /** Largest corner excursion (normalised frame units) over that time. 2% of the frame in
   * half a second is about a pixel of blur per 1/30 s exposure on a 1080p camera, which
   * the set line survives. */
  steadyDistance?: number
  /** How long (ms) a captured card must be gone before the next one counts as new. */
  absentMs?: number
  /** Hash distance from the captured card at or above which the picture is another card.
   * Measured over 110 real card images at the live crop's size: the same card under corner
   * jitter, exposure change, glare or a finger over its edge stays ≤ 64 bits, and of 11,990
   * different-card pairs (closer orientation of the two) four are under 68, none under 64.
   * Set just past the former: a replaced card missed is visible, one invented isn't. */
  changedDistance?: number
  /** Consecutive ticks the picture must be another card, and … */
  changedTicks?: number
  /** … how close those ticks must be to each other: a hand or a blurred, still-falling card
   * also looks different, but not the *same* kind of different twice. */
  settledDistance?: number
  /** Most time (ms) a single tick may contribute, so a stalled main thread between two
   * ticks can't pass for half a second of observed stillness or absence. */
  maxTickMs?: number
}

/** What one live-detection tick saw. */
export interface PresenceTick {
  nowMs: number
  /** The displayed (green) outline, or null when there is none. */
  outline: Quad | null
  /** Whether the detector found any card-like quad this tick. */
  detected: boolean
  /** Whether this tick's detection supports the outline (false while a dropout is bridged). */
  supported: boolean
  /** Hash of the picture inside the outline, or where it last was when nothing is detected.
   * Only needed while {@link CardPresence.needsHash}; null when unavailable. */
  hash: Uint8Array | null
}

export interface CardPresence {
  observe: (tick: PresenceTick) => void
  /** Whether the next tick should carry a hash (a captured card is being watched). */
  needsHash: () => boolean
  /** True when the card in view hasn't been captured yet. */
  fresh: () => boolean
  /** True when a fresh card is outlined and has been held still long enough. */
  ready: () => boolean
  /** The card in view was captured; `hashes` are its fingerprint each way up. */
  captured: (hashes: readonly Uint8Array[]) => void
  /** Whether this picture (a plain hash) still shows the captured card. */
  shows: (hash: Uint8Array) => boolean
  /** Count the captured card as new again, because what was captured wasn't used. It has to be
   * held still afresh, so the signal drops before it can rise. */
  release: () => void
  /** A capture was refused: nothing consumed, but stillness has to be earned again. */
  rejected: () => void
  /** The camera stopped. Timers restart; a captured card stays captured, so resuming over
   * the same card doesn't offer it again. */
  interrupted: () => void
}

export function createCardPresence(options: CardPresenceOptions = {}): CardPresence {
  const steadyNeeded = options.steadyMs ?? 500
  const steadyDistance = options.steadyDistance ?? 0.02
  const absentNeeded = options.absentMs ?? 600
  const changedDistance = options.changedDistance ?? 68
  const changedTicks = options.changedTicks ?? 3
  const settledDistance = options.settledDistance ?? 48
  const maxTickMs = options.maxTickMs ?? 250

  let consumed: readonly Uint8Array[] | null = null
  let lastMs: number | null = null
  let anchor: Quad | null = null
  let steadyFor = 0
  let supported = false
  let absentFor = 0
  let changes = 0
  let changedHash: Uint8Array | null = null

  const forget = () => {
    consumed = null
    absentFor = 0
    changes = 0
    changedHash = null
  }
  const looksCaptured = (hash: Uint8Array) =>
    consumed!.some((reference) => hamming(reference, hash) < changedDistance)

  function trackStillness(tick: PresenceTick, elapsed: number): void {
    if (!tick.outline) {
      anchor = null
      steadyFor = 0
    } else if (tick.supported) {
      if (anchor && maxCornerDistance(anchor, tick.outline) <= steadyDistance) {
        steadyFor += elapsed
      } else {
        anchor = tick.outline
        steadyFor = 0
      }
    }
    // A bridged dropout neither adds stillness nor throws away what was observed.
  }

  function trackAbsence(tick: PresenceTick, elapsed: number): void {
    if (tick.outline && tick.supported) absentFor = 0
    else if (!tick.detected) {
      absentFor = tick.hash && looksCaptured(tick.hash) ? 0 : absentFor + elapsed
      if (absentFor >= absentNeeded) forget()
    }
    // A stray, unconfirmed quad says nothing either way.
  }

  function trackChange(tick: PresenceTick): void {
    if (!tick.supported || !tick.hash) return
    if (looksCaptured(tick.hash)) {
      changes = 0
      changedHash = null
      return
    }
    const settled = changedHash !== null && hamming(changedHash, tick.hash) <= settledDistance
    changes = settled ? changes + 1 : 1
    changedHash = tick.hash
    if (changes >= changedTicks) forget()
  }

  return {
    observe(tick) {
      const elapsed = lastMs === null ? 0 : Math.min(maxTickMs, Math.max(0, tick.nowMs - lastMs))
      lastMs = tick.nowMs
      supported = tick.supported && tick.outline !== null
      trackStillness(tick, elapsed)
      if (consumed) trackAbsence(tick, elapsed)
      if (consumed) trackChange(tick)
    },
    needsHash: () => consumed !== null,
    fresh: () => consumed === null,
    ready: () => consumed === null && supported && steadyFor >= steadyNeeded,
    captured(hashes) {
      forget()
      consumed = hashes
    },
    shows: (hash) => consumed !== null && looksCaptured(hash),
    release() {
      forget()
      anchor = null
      steadyFor = 0
    },
    rejected() {
      anchor = null
      steadyFor = 0
    },
    interrupted() {
      lastMs = null
      anchor = null
      steadyFor = 0
      supported = false
      absentFor = 0
      changes = 0
      changedHash = null
    },
  }
}
