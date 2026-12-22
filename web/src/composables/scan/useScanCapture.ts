import { readonly, ref, type Ref } from 'vue'
import type { ScanMatch as ApiScanMatch } from '@/lib/api'
import type { ScanCapture } from '@/composables/useCardScanner'
import { useScanMutation } from '@/composables/useScan'
import { scanProblemFor, type ScanProblemCode } from '@/composables/scan/scanProblem'
import type { ScanMatch, useScanPrinting } from '@/composables/scan/useScanPrinting'
import { hintStrength, isUncertain, matchIdentity, showsOtherPrinting } from '@/lib/scan/match'
import { parseSetHint, type SetHint } from '@/lib/scan/ocr'

// What one capture does to a scanning session: identify the card, then start a match, refine the
// one on screen, count another copy of it, or hold a doubtful read for the user. The session
// (`useScanSession`) owns the match, its counts and every write; this decides between them.
//
// The same card seen again is one of three things, decided in `handleSameCard`: a better read of
// the card on screen (its auto-picked printing is weighed again — never a printing or counts the
// user chose), another physical copy of it (hands-free, when the capture is `fresh`: one more
// pending copy), or — by hand — an offer to add another copy, since a second tap on the same card
// is usually a retry.

/** How many name candidates to keep for the confirm/correct dropdown (from the distinct
 * names of the top visual matches). */
const NAME_CANDIDATE_LIMIT = 8

/** Ranked printings a scan asks for (the server's cap): a much-reprinted artwork's near-tied
 * printings would otherwise push the card's other artworks, and other cards, off the list. */
const MATCH_LIMIT = 25

/** How a capture was made. */
export interface CaptureContext {
  /** Hands-free took it, not the user: a doubtful read then never touches the card on screen. */
  auto?: boolean
  /** The caller can capture again: a doubtful read changes nothing yet and answers `unsure`. */
  canRetake?: boolean
}

/** `matched` = a new card is on screen; `copy` = one more pending copy of the one already there;
 * `same` = that card again, nothing counted; `unmatched` = no card (see `scanProblem`); the
 * rest were not taken in and leave the card on screen as it was — `busy` because the panel was in
 * the middle of something, `refused` because the card on screen couldn't be saved, `unsure`
 * because an automatic capture came out doubtful. */
export type CaptureOutcome =
  | 'matched'
  | 'copy'
  | 'same'
  | 'unmatched'
  | 'busy'
  | 'refused'
  | 'unsure'

/** The session's state and steps a capture works through. */
export interface ScanCaptureSession {
  game: Ref<string>
  /** Hands-free scanning is on: a fresh capture of the card on screen is another copy. */
  handsFree: Readonly<Ref<boolean>>
  match: Ref<ScanMatch | null>
  candidates: Ref<ApiScanMatch[]>
  printing: Pick<ReturnType<typeof useScanPrinting>, 'selectedId' | 'prints' | 'repick'>
  scanProblem: Ref<ScanProblemCode | null>
  copyOffer: Ref<{ foil: boolean } | null>
  uncertain: Ref<boolean>
  seeded: Ref<boolean>
  resolving: Ref<boolean>
  finalizing: Readonly<Ref<boolean>>
  undoing: Readonly<Ref<boolean>>
  currentSettled: Readonly<Ref<boolean>>
  commitError: Readonly<Ref<boolean>>
  /** The user chose the printing on screen. */
  printingChosen: () => boolean
  /** The user edited its counts. */
  countsEdited: () => boolean
  /** Its counts differ from what is already written. */
  copyPending: () => boolean
  /** The save a Stop, navigation or page-hide has under way. */
  finalizeInFlight: () => Promise<boolean> | null
  startMatch: (next: ScanMatch, doubtful?: boolean) => void
  addCopy: (foil: boolean) => void
  commitCurrent: () => Promise<boolean>
  clearProblem: () => void
}

/** The chosen name, then the other distinct names of the ranked visual matches, best first,
 * capped — the correction dropdown (if the pick is wrong, a runner-up may be right). */
function uniqueNames(name: string, matches: ApiScanMatch[]): string[] {
  const out: string[] = [name]
  for (const m of matches) {
    if (out.length >= NAME_CANDIDATE_LIMIT) break
    if (!out.includes(m.card.name)) out.push(m.card.name)
  }
  return out
}

export function useScanCapture(session: ScanCaptureSession) {
  const { game, handsFree, match, candidates, printing, scanProblem, copyOffer, uncertain } =
    session
  const { seeded, resolving, finalizing, undoing, currentSettled, commitError } = session
  const scanMutation = useScanMutation()

  // A fresh card was captured but never reached the panel (offline, a save in the way, too
  // doubtful), so it is still owed: a retry of the same physical card counts as fresh, and
  // hands-free scans it again (`useAutoCapture`). Ends when a capture is taken in, or when the
  // user counts the card some other way.
  const owed = ref(false)
  // Every printing a scan of this session listed: the server holds a fingerprint for these, so one
  // of them missing from a later answer means it looked worse, not that it is unknown.
  const ranked = new Set<string>()

  /**
   * The card on screen, seen again. Better evidence — more of the set line read, or a closer
   * visual match — is kept, and weighs the printing again as long as it is still our guess about
   * a copy that is still pending. A foil star the first capture missed moves the scanned copy
   * onto foil (never the other way round). Counts the user edited are left alone by both.
   */
  function refineMatch(matches: ApiScanMatch[], hint: SetHint) {
    const current = match.value
    if (!current) return
    const before = candidates.value[0]?.distance ?? Infinity
    const after = matches[0]?.distance ?? Infinity
    if (after <= before) candidates.value = matches
    const betterHint = hintStrength(hint) > hintStrength(current.hint)
    const newFoil = hint.foil === true && current.hint.foil !== true
    if (betterHint || newFoil) {
      const merged = betterHint ? { ...hint } : { ...current.hint }
      if (newFoil || current.hint.foil === true) merged.foil = true
      match.value = { ...current, hint: merged }
    }
    // Nothing pending = this copy is already written; another printing would write it twice.
    if (session.countsEdited() || !seeded.value || !session.copyPending()) return
    if (!session.printingChosen() && (betterHint || after < before)) printing.repick()
    // Left to the seed watcher: a re-pick above needs its own baseline first.
    if (newFoil) seeded.value = false
  }

  /** A doubtful automatic read. With a card on screen it changes nothing there — it could be that
   * card misread, a second copy or another card — and waits for the user, who can finish the
   * card on screen, count the copy or scan it by hand. Null when there is nothing to protect, or
   * a tap decided: the read is then shown like any match, marked for a check. */
  function holdDoubtful(name: string, hint: SetHint, context: CaptureContext) {
    if (!context.auto) return null
    if (!context.canRetake) {
      if (!match.value) return null
      scanProblem.value = 'uncertain'
      copyOffer.value = name === match.value.name ? { foil: hint.foil === true } : null
    }
    return 'unsure' as const
  }

  /** A capture that resolved to the card on screen; null when it is a different physical card
   * after all (another printing), to be handled like any new card. */
  function handleSameCard(
    matches: ApiScanMatch[],
    hint: SetHint,
    fresh: boolean,
    doubtful: boolean,
  ): CaptureOutcome | null {
    const current = match.value
    if (!current) return null
    scanProblem.value = null
    const anotherCard = fresh && handsFree.value
    // A clear second read of the same card settles the first.
    if (!doubtful && !anotherCard) uncertain.value = false
    if (anotherCard && !doubtful && seeded.value) {
      const other = showsOtherPrinting({
        selectedId: printing.selectedId.value,
        prints: printing.prints.value,
        hint,
        matches,
        name: current.name,
        selectedRanked: ranked.has(printing.selectedId.value),
      })
      if (other) return null
      session.addCopy(hint.foil === true)
      return 'copy'
    }
    refineMatch(matches, hint)
    copyOffer.value = { foil: hint.foil === true || match.value?.hint.foil === true }
    return 'same'
  }

  /**
   * Process a capture. Identifies the card **visually** (its fingerprint → the match endpoint,
   * with an exact set line able to settle a close call), and pins the exact printing from the
   * OCR'd set line. A genuinely different card commits the one on screen and swaps in the new
   * match; an unrecognised one leaves the current match untouched.
   */
  async function handleCapture(
    capture: ScanCapture,
    context: CaptureContext = {},
  ): Promise<CaptureOutcome> {
    const fresh = capture.fresh || owed.value
    const outcome = await resolveCapture(capture, fresh, context)
    owed.value = fresh && ['unmatched', 'busy', 'refused', 'unsure'].includes(outcome)
    return outcome
  }

  async function resolveCapture(
    capture: ScanCapture,
    fresh: boolean,
    context: CaptureContext,
  ): Promise<CaptureOutcome> {
    // Don't advance past a match whose baseline is still loading — commit it first.
    if (finalizing.value || undoing.value || !currentSettled.value) return 'busy'
    resolving.value = true
    try {
      const hint: SetHint = { ...parseSetHint(capture.setText), foil: capture.foil }
      let matches: ApiScanMatch[]
      try {
        const res = await scanMutation.mutateAsync({
          game: game.value,
          fingerprints: capture.fingerprints,
          printingFingerprints: capture.printingFingerprints,
          topK: MATCH_LIMIT,
          setCode: hint.setCode,
          collectorNumber: hint.collectorNumber,
        })
        matches = res.data
        for (const { card } of matches) ranked.add(card.id)
      } catch (error) {
        // Say which failure it was and leave the current card untouched; the next capture
        // retries.
        scanProblem.value = scanProblemFor(error)
        return 'unmatched'
      }
      const chosen = matchIdentity(matches, hint)
      if (!chosen) {
        scanProblem.value = 'unrecognized'
        return 'unmatched'
      }
      const name = chosen.card.name
      const doubtful = isUncertain(matches, chosen, hint)
      // A page-hide can start saving the card on screen while the scan is out. Let it land, so
      // what follows edits counts it has already read.
      const saving = session.finalizeInFlight()
      if (saving) await saving
      const held = doubtful ? holdDoubtful(name, hint, context) : null
      if (held) return held
      // The camera still on a card whose name the user corrected reads the old name again: that
      // is still the card on screen, not a new one.
      const same =
        match.value && (name === match.value.name || (!fresh && name === match.value.ocrName))
      if (same) {
        const outcome = handleSameCard(matches, hint, fresh, doubtful)
        if (outcome) return outcome
      }
      // Hands-free, a doubtful card nobody checked, read again as something else without having
      // left the view, was misread: the new read replaces it instead of adding both.
      const misread = handsFree.value && uncertain.value && !session.countsEdited() && !fresh
      if (!misread) await session.commitCurrent()
      // A failed save keeps the current card on screen rather than silently replacing (and
      // losing) it; the next capture retries the commit. Leave candidates untouched so the
      // strip keeps showing the retained match, not the (not yet committed) new scan.
      if (commitError.value) {
        if (match.value) return 'refused'
        // Nothing to lose: an old error (a failed undo) must not refuse every scan after it.
        session.clearProblem()
      }
      candidates.value = matches
      session.startMatch(
        { ocrName: name, hint, candidates: uniqueNames(name, matches), name, source: 'scan' },
        doubtful,
      )
      return 'matched'
    } finally {
      resolving.value = false
    }
  }

  /** The fresh card a capture owed has been dealt with some other way. */
  function settleOwed() {
    owed.value = false
  }

  return { handleCapture, owed: readonly(owed), settleOwed }
}
