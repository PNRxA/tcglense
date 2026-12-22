import { computed, nextTick, reactive, ref, watch, type Ref } from 'vue'
import type { Card, CollectionQuantities, ScanMatch as ApiScanMatch } from '@/lib/api'
import {
  COLLECTION_DESTINATION,
  sameScanTarget,
  type ScanDestinationKey,
} from '@/lib/scanDestination'
import { useScanCapture } from '@/composables/scan/useScanCapture'
import { useScanPrinting, type ScanMatch } from '@/composables/scan/useScanPrinting'
import { useScanLog, type ManualAdd, type SessionEntry } from '@/composables/scan/useScanLog'
import { holdingsDestinationInfo, useScanTargets } from '@/composables/scan/useScanTargets'
import { ScanCommitError, type ScanCommitCode } from '@/composables/scan/types'
import type { ScanProblemCode } from '@/composables/scan/scanProblem'

export type { CaptureContext, CaptureOutcome } from '@/composables/scan/useScanCapture'
export type { ScanMatch } from '@/composables/scan/useScanPrinting'
export type { ManualAdd, SessionEntry } from '@/composables/scan/useScanLog'

// Orchestrates one scanning session: turn a captured card into a confirmed catalog match,
// let the user tweak the printing/counts, and commit it to the session's **destination** when
// the *next* card is shown (the rapid-add rhythm). The destination — the collection, the wish
// list, a binder or a deck — is a writer behind one seam (`scan/useScanTargets`): this module
// owns the rhythm (tentative until the next scan, Stop, navigation or page-hide; a shared
// in-flight commit; a failed save keeps the match on screen with its error) and the log, and
// asks the active writer for the one write. It deliberately does NOT use useOwnedCountEditor:
// that editor auto-saves 350ms after each change, but a scanner must stay tentative until the
// next card appears.
//
// Counts come in two modes (`ScanWriter.mode`): for the twin surfaces the panel edits the
// holding's ABSOLUTE total (owned + the scanned copy); for a binder or deck it edits the copies
// to put in now (additive, from zero). Either way `seedBase` is what is already written and
// `target` what the panel would make it, so a repeat commit of an untouched panel is a no-op.
//
// What a capture does to the card on screen (a new match, a better read, another copy, a hold)
// is `scan/useScanCapture`, which works through the state and steps handed to it below.

/** Regular copies a fresh scan proposes — you showed the camera one card. */
const SCANNED_COPIES = 1

const ZERO: CollectionQuantities = { quantity: 0, foil_quantity: 0 }

/** Why the last commit didn't land (the card stays tentative). */
export interface ScanCommitProblem {
  code: ScanCommitCode
  message: string
}

function sameCounts(a: CollectionQuantities, b: CollectionQuantities): boolean {
  return a.quantity === b.quantity && a.foil_quantity === b.foil_quantity
}

export interface ScanSessionOptions {
  /** The destination names a binder/deck that no longer exists (`useScanDestinationChoice`'s
   * `invalid`): the session falls back to the collection whenever this is true and nothing is
   * locked, without committing to the gone place. */
  destinationInvalid?: Ref<boolean>
  /** Hands-free scanning is on: a fresh capture of the card on screen is another copy. */
  handsFree?: Ref<boolean>
}

export function useScanSession(
  game: Ref<string>,
  destination: Ref<ScanDestinationKey> = ref(COLLECTION_DESTINATION),
  options: ScanSessionOptions = {},
) {
  // A Stop/navigation finalizer can race the auto-advance commit. Share the same promise so
  // both callers wait for one write instead of either double-writing or treating the in-flight
  // commit as a failed/no-op save.
  let commitInFlight: Promise<boolean> | null = null
  let finalizeInFlight: Promise<boolean> | null = null
  let undoInFlight: Promise<boolean> | null = null
  // Set only for the one commit the user's explicit "add it to my collection too" yes resends.
  let consentGranted = false

  const match = ref<ScanMatch | null>(null)
  const seeded = ref(false)
  const resolving = ref(false)
  const finalizing = ref(false)
  const undoing = ref(false)
  // Why the last capture found no card (null once one does) — nothing within the visual
  // confidence radius, or a request that never got its answer.
  const scanProblem = ref<ScanProblemCode | null>(null)
  // A same-card scan that counted nothing: the finish "Add another copy" would add.
  const copyOffer = ref<{ foil: boolean } | null>(null)
  // Another card looked about as close to the one on screen, and the user hasn't checked it yet.
  const uncertain = ref(false)
  // The user chose this printing, or these counts: a later read never changes them.
  let printingChosen = false
  let countsEdited = false
  const commitError = ref(false)
  const commitProblem = ref<ScanCommitProblem | null>(null)
  /** What the last Undo couldn't reverse, in words (empty when it reversed everything). */
  const undoProblems = ref<string[]>([])
  /** Set when the session fell back to the collection because its binder/deck was gone. */
  const destinationNotice = ref<string | null>(null)
  // The exact write a `not_in_collection` refusal asked about — the one card and counts the
  // user's "Add to both" yes covers. Approval resends only while the panel still holds it.
  let consentSubject: { cardId: string; target: CollectionQuantities } | null = null
  // While the invalid-destination fallback moves an open match onto the collection, the seed
  // watcher holds off until the collection's baseline query has caught up (see below).
  let reseeding = false
  /** The session switch "Also add scanned cards to my collection" for a linked binder — the
   * user's explicit yes for this session. Off by default, reset on every destination change,
   * never persisted. */
  const addToCollection = ref(false)
  // The ranked visual matches from the last capture (nearest first) — shown as a
  // pickable strip so the user can correct a weak/wrong top match by tapping the right
  // card (its art, not just a name).
  const candidates = ref<ApiScanMatch[]>([])
  const { log, add: addEntry, remove: removeEntry, logManual } = useScanLog()

  const actionsLocked = () => finalizing.value || resolving.value || undoing.value
  const actionsLockedRef = computed(actionsLocked)

  const printing = useScanPrinting(game, match, candidates, () => {
    seeded.value = false
  })
  const { selectedId, selectedCard, printsLoading, printsError } = printing
  const targets = useScanTargets(game, destination, selectedId)
  const countMode = computed(() => targets.writer.value.mode)

  // What the panel would make the counts on commit, user-adjustable.
  const target = reactive<CollectionQuantities>({ ...ZERO })
  // Frozen baseline that `target` was seeded from — what is already written. The live owned
  // query can refetch while the user edits; absolute writes and session-log Undo must still
  // compare against the baseline behind the tentative delta.
  const seedBase = reactive<CollectionQuantities>({ ...ZERO })

  const owned = computed<CollectionQuantities>(() =>
    countMode.value === 'absolute' ? targets.baseline.value : { ...seedBase },
  )
  const ownedReady = targets.baselineReady
  const ownedError = targets.baselineError
  function retryOwned() {
    if (actionsLocked()) return
    targets.retryBaseline()
  }
  function retryPrintings() {
    if (actionsLocked()) return
    printing.retry()
  }
  // The steppers/commit are trustworthy only once the seed has been applied off a settled
  // baseline.
  const ready = computed(() => seeded.value)

  // Whether it's safe to commit the current match and advance to a new one: nothing to
  // commit, the baseline has seeded, or it settled into a terminal "no printing" state.
  // Guards against a fast double-scan advancing before the previous card's holding loads —
  // its commit would be skipped (unseeded) and the card silently dropped.
  const currentSettled = computed(
    () =>
      !match.value ||
      ready.value ||
      (!printsLoading.value && !printsError.value && !selectedCard.value),
  )

  function selectId(id: string) {
    if (actionsLocked()) return
    markReviewed()
    if (id !== selectedId.value) carryPending()
    printingChosen = true
    printing.applySelectedId(id)
  }

  // Seed the target counts off the settled baseline: the base counts plus the scanned copy,
  // routed to foil when the scanner's visual detector found a printed foil star (else regular).
  // The user still sees both steppers and can correct it before it commits.
  // `delta` (the pending copies of the same card, carried over from another printing or
  // destination) replaces the default scanned copy.
  function seedTarget(delta?: CollectionQuantities) {
    const base = countMode.value === 'absolute' ? targets.baseline.value : ZERO
    seedBase.quantity = base.quantity
    seedBase.foil_quantity = base.foil_quantity
    const foil = match.value?.hint.foil === true
    const add = delta ?? {
      quantity: foil ? 0 : SCANNED_COPIES,
      foil_quantity: foil ? SCANNED_COPIES : 0,
    }
    target.quantity = seedBase.quantity + add.quantity
    target.foil_quantity = seedBase.foil_quantity + add.foil_quantity
    if (!delta) countsEdited = false
    seeded.value = true
  }

  // The pending copies to carry across a re-seed of the same card (consumed by the next seed).
  let carriedDelta: CollectionQuantities | undefined

  function seedIfReady() {
    if (reseeding || seeded.value || !selectedId.value || !ownedReady.value) return
    const delta = carriedDelta
    carriedDelta = undefined
    seedTarget(delta)
  }

  // Seed once per printing, off the settled baseline. `seeded` is watched too: a printing
  // cleared and picked again within one flush looks unchanged to `selectedId`.
  watch([selectedId, ownedReady, seeded], seedIfReady, { immediate: true })

  /** Correcting the printing or name says which card it is, not how many: keep the pending copies
   * and their finish. Nothing pending (or a correction still seeding) leaves things as they are. */
  function carryPending() {
    if (!seeded.value) return
    const delta = pendingDelta()
    carriedDelta = delta.quantity + delta.foil_quantity > 0 ? delta : undefined
  }

  function pendingDelta(): CollectionQuantities {
    return {
      quantity: Math.max(0, target.quantity - seedBase.quantity),
      foil_quantity: Math.max(0, target.foil_quantity - seedBase.foil_quantity),
    }
  }

  /** The user has looked at the card on screen and acted on it. A read held behind it is another
   * matter: only counting that card settles it (`settleHeld`). */
  function markReviewed() {
    uncertain.value = false
  }

  function dropHeldNotice() {
    if (scanProblem.value === 'uncertain') scanProblem.value = null
  }

  /** The user counted the captured card that never reached the panel, so it is owed no more. */
  function settleHeld() {
    dropHeldNotice()
    capturing.settleOwed()
  }

  function startMatch(next: ScanMatch, doubtful = false) {
    match.value = next
    carriedDelta = undefined
    uncertain.value = doubtful
    scanProblem.value = null
    copyOffer.value = null
    printingChosen = false
    printing.selectedName.value = next.name
    printing.applySelectedId('')
  }

  /** Switch the resolved name to another candidate (re-resolves printings + counts). */
  function setName(name: string) {
    if (actionsLocked()) return
    if (!match.value || name === match.value.name) return
    markReviewed()
    carryPending()
    match.value = { ...match.value, name }
    printingChosen = false
    printing.selectedName.value = name
    printing.applySelectedId('')
  }

  /** Pick one of the ranked visual candidates (a tap on the pick strip): switch to its
   * name if different, then select that exact printing. */
  function pickCandidate(card: Card) {
    if (actionsLocked()) return
    if (!match.value) return
    markReviewed()
    if (card.name !== match.value.name) setName(card.name)
    else if (card.id !== selectedId.value) carryPending()
    printingChosen = true
    printing.applySelectedId(card.id)
  }

  function adjust(which: 'quantity' | 'foil_quantity', delta: number) {
    if (!seeded.value || actionsLocked()) return
    markReviewed()
    target[which] = Math.max(0, target[which] + delta)
    countsEdited = true
    if (delta <= 0) return
    // With a same-card scan waiting for an answer, one more copy is the answer.
    if (copyOffer.value) settleHeld()
    copyOffer.value = null
  }

  /** One more pending copy of the card on screen: on top of the holding's total, or one more to
   * put in the binder or deck — `target` minus `seedBase` is the pending copies either way. */
  function addCopy(foil: boolean) {
    target[foil ? 'foil_quantity' : 'quantity'] += SCANNED_COPIES
    countsEdited = true
    copyOffer.value = null
  }

  /** The user's yes to a same-card scan being a second physical copy. */
  function addAnotherCopy() {
    if (!copyOffer.value || !seeded.value || actionsLocked()) return
    markReviewed()
    settleHeld()
    addCopy(copyOffer.value.foil)
  }

  /** Copies the next commit would add, for the status line. */
  const pendingCopies = computed(() => {
    if (!seeded.value) return 0
    const { quantity, foil_quantity } = pendingDelta()
    return quantity + foil_quantity
  })

  function clearProblem() {
    commitError.value = false
    commitProblem.value = null
    consentSubject = null
  }

  // A "add it to your collection too?" question is about one card and counts: once the panel
  // holds anything else (another printing or name, other counts), drop it, so the next commit
  // asks again for what is actually on screen rather than the yes covering a different write.
  watch(
    [selectedId, () => match.value?.name, () => target.quantity, () => target.foil_quantity],
    () => {
      if (commitProblem.value?.code === 'not_in_collection' && !panelIsConsentSubject()) {
        clearProblem()
      }
    },
  )

  function panelIsConsentSubject(): boolean {
    const subject = consentSubject
    return (
      !!subject &&
      seeded.value &&
      selectedCard.value?.id === subject.cardId &&
      sameCounts(target, subject.target)
    )
  }

  function clearCurrent() {
    match.value = null
    carriedDelta = undefined
    markReviewed()
    dropHeldNotice()
    printing.selectedName.value = ''
    printing.applySelectedId('')
    seeded.value = false
    clearProblem()
    copyOffer.value = null
    candidates.value = []
  }

  /** Drop the on-screen match without adding it (a misread you don't want). */
  function discardCurrent() {
    if (actionsLocked()) return
    clearCurrent()
  }

  /** Explicitly add the current match now, then clear the panel for the next card. On a
   * failed save the panel is kept (with the error) so it can be retried. */
  async function confirmCurrent(): Promise<void> {
    if (actionsLocked()) return
    if (await finalizeCurrent()) clearCurrent()
  }

  /** Write the current match to the destination, unless nothing changed. Logs the write with
   * its receipt for undo. Returns whether a write actually happened. */
  function commitCurrent(): Promise<boolean> {
    if (commitInFlight) return commitInFlight
    const card = selectedCard.value
    if (!card || !seeded.value) return Promise.resolve(false)
    const previous = { ...seedBase }
    const next = { ...target }
    if (sameCounts(next, previous)) return Promise.resolve(false)
    const writer = targets.writer.value
    const mode = writer.mode
    // Additive: only what goes in beyond what this panel already wrote (never a removal).
    const counts =
      mode === 'absolute'
        ? next
        : {
            quantity: Math.max(0, next.quantity - previous.quantity),
            foil_quantity: Math.max(0, next.foil_quantity - previous.foil_quantity),
          }
    if (mode === 'additive' && counts.quantity + counts.foil_quantity === 0) {
      return Promise.resolve(false)
    }
    const info = targets.info.value
    const source = match.value?.source ?? 'scan'
    const opts = { addToCollection: addToCollection.value || consentGranted }
    commitInFlight = (async () => {
      try {
        const receipt = await writer.commit(card, counts, previous, opts)
        clearProblem()
        undoProblems.value = []
        // The written counts are this panel's baseline now. Without the rebase, a second
        // commit of the same untouched match would write again and log a second entry for one
        // physical card — reachable because the auto-advance commit and a Stop/page-hide
        // finalize both target the on-screen match and only share `commitInFlight` while one
        // is actually in flight.
        seedBase.quantity = next.quantity
        seedBase.foil_quantity = next.foil_quantity
        addEntry({
          card,
          quantity: counts.quantity,
          foil_quantity: counts.foil_quantity,
          previous: mode === 'absolute' ? previous : { ...ZERO },
          source,
          destination: info,
          mode,
          receipt,
        })
        return true
      } catch (error) {
        const landed = error instanceof ScanCommitError ? error.landed : undefined
        if (landed) {
          // Part of the write stayed although the commit failed (a rollback that couldn't take
          // everything back): log it with its own receipt so Undo reaches it, and count it as
          // written so a retry sends only the rest.
          seedBase.quantity += landed.counts.quantity
          seedBase.foil_quantity += landed.counts.foil_quantity
          addEntry({
            card,
            quantity: landed.counts.quantity,
            foil_quantity: landed.counts.foil_quantity,
            previous: { ...ZERO },
            source,
            destination: info,
            mode,
            receipt: landed.receipt,
          })
        }
        commitError.value = true
        commitProblem.value =
          error instanceof ScanCommitError
            ? { code: error.code, message: error.message }
            : { code: 'failed', message: "Couldn't save the last card." }
        consentSubject =
          commitProblem.value.code === 'not_in_collection'
            ? { cardId: card.id, target: { ...next } }
            : null
        return false
      } finally {
        commitInFlight = null
      }
    })()
    return commitInFlight
  }

  /** Move the tentative panel's absolute baseline to counts someone else just wrote for the
   * printing it is holding on that surface, keeping the user's pending delta (normally the +1
   * scanned copy) on top. Writes there are ABSOLUTE, so without this a commit would overwrite
   * that other write instead of adding to it. Shared by Undo and by the add-by-name box. */
  function rebaseTentative(
    card: Card,
    counts: CollectionQuantities,
    surface: 'collection' | 'wishlist',
  ) {
    if (destination.value.kind !== surface || countMode.value !== 'absolute') return
    if (selectedCard.value?.id !== card.id || !seeded.value) return
    const quantityDelta = target.quantity - seedBase.quantity
    const foilDelta = target.foil_quantity - seedBase.foil_quantity
    seedBase.quantity = counts.quantity
    seedBase.foil_quantity = counts.foil_quantity
    target.quantity = Math.max(0, seedBase.quantity + quantityDelta)
    target.foil_quantity = Math.max(0, seedBase.foil_quantity + foilDelta)
  }

  /** File a write made by the page's add-by-name box in this session's history, with the same
   * one-tap undo a scanned card gets — against `surface`, the list the box actually wrote to,
   * never the destination chosen now: a debounced save can land after the user has switched
   * destination (and the box has unmounted). */
  function logManualEntry(manual: ManualAdd, surface: 'collection' | 'wishlist'): void {
    if (sameCounts(manual.previous, manual)) return
    // Typed because the camera didn't take it: scanning that card again would count it twice.
    const { quantity, foil_quantity, previous } = manual
    if (quantity + foil_quantity > previous.quantity + previous.foil_quantity) settleHeld()
    rebaseTentative(manual.card, manual, surface)
    logManual(manual, holdingsDestinationInfo(surface), surface, game.value)
  }

  /** Wait for printing resolution and baseline seeding, then save the tentative card.
   * Returns whether it is safe for Stop/navigation to discard the local panel. A printing
   * pagination error or holding error returns false and leaves the match visible for retry. */
  async function runFinalizeCurrent(): Promise<boolean> {
    const pendingUndo = undoInFlight
    if (pendingUndo && !(await pendingUndo)) return false
    if (!match.value) return true
    const printingBlocked = () => printsError.value && !selectedCard.value
    if (!currentSettled.value && !ownedError.value && !printingBlocked()) {
      await new Promise<void>((resolve) => {
        const stop = watch([currentSettled, ownedError, printsError, selectedCard, match], () => {
          // A printing error blocks auto-resolution only while no loaded printing has been
          // chosen manually. After a choice, keep waiting for that printing's baseline.
          if (currentSettled.value || ownedError.value || printingBlocked() || !match.value) {
            stop()
            resolve()
          }
        })
      })
    }
    if (!match.value) return true
    if (!ready.value) return false
    await commitCurrent()
    return !commitError.value
  }

  function finalizeCurrent(): Promise<boolean> {
    if (finalizeInFlight) return finalizeInFlight
    if (!match.value && !undoInFlight) return Promise.resolve(true)
    finalizing.value = true
    finalizeInFlight = runFinalizeCurrent().finally(() => {
      finalizing.value = false
      finalizeInFlight = null
    })
    return finalizeInFlight
  }

  /** The user's explicit yes to a linked binder's "add it to your collection too?": resend
   * the tentative card once with `add_to_collection`, then clear the panel. */
  async function approveCollectionAdd(): Promise<void> {
    if (actionsLocked() || commitProblem.value?.code !== 'not_in_collection') return
    // The yes covers exactly the refused card and counts; a panel edited since then (the
    // watcher normally drops the question first) is asked about again, never sent on it.
    if (!panelIsConsentSubject()) {
      clearProblem()
      return
    }
    consentGranted = true
    try {
      if (await finalizeCurrent()) clearCurrent()
    } finally {
      consentGranted = false
    }
  }

  /** The user said no: keep the card tentative (to correct or discard), drop the question. */
  function declineCollectionAdd() {
    if (commitProblem.value?.code === 'not_in_collection') clearProblem()
  }

  /**
   * Change where the session writes. A different place first commits the tentative card to
   * the *old* destination; if that save fails, the destination stays and the error shows.
   * A binder's gaps-only flag is a sub-option of the same place and changes without a commit.
   */
  async function switchDestination(next: ScanDestinationKey): Promise<boolean> {
    if (actionsLocked()) return false
    if (sameScanTarget(destination.value, next)) {
      destination.value = next
      return true
    }
    if (match.value) {
      if (!(await finalizeCurrent())) return false
      clearCurrent()
    }
    destination.value = next
    addToCollection.value = false
    targets.deckSection.value = 'auto'
    clearProblem()
    destinationNotice.value = null
    return true
  }

  /**
   * The destination's binder/deck is gone: move to the collection **without** committing to
   * it (that write could only fail, and a failed switch would leave the session aimed at a
   * place that doesn't exist). An open match stays on screen — its printing kept, its pending
   * edit carried over — re-seeded off the collection's baseline, and commits there through the
   * normal path; the notice says why.
   */
  async function fallBackFromInvalid(): Promise<void> {
    const gone = destination.value.kind
    if (gone !== 'binder' && gone !== 'deck') return
    const delta = seeded.value ? pendingDelta() : undefined
    const hadMatch = match.value !== null
    // Unseed in the same tick as the switch, so no commit can send the old additive panel to
    // the collection's absolute write; hold the seed watcher until the baseline query has seen
    // the new destination (its options update in the next flush).
    reseeding = true
    seeded.value = false
    destination.value = COLLECTION_DESTINATION
    addToCollection.value = false
    targets.deckSection.value = 'auto'
    clearProblem()
    destinationNotice.value =
      `That ${gone} is no longer available, so this session now scans into your collection.` +
      (hadMatch ? ' The card on screen will be added there.' : '')
    try {
      await nextTick()
    } finally {
      reseeding = false
    }
    carriedDelta = delta && delta.quantity + delta.foil_quantity > 0 ? delta : undefined
    seedIfReady()
  }

  if (options.destinationInvalid) {
    const invalid = options.destinationInvalid
    // Retried whenever the destination is invalid and nothing is locked — a capture, finalize
    // or undo in flight defers it rather than dropping it.
    watch(
      [invalid, actionsLockedRef],
      ([bad, locked]) => {
        if (bad && !locked) void fallBackFromInvalid()
      },
      { immediate: true },
    )
  }

  /** Start a tentative match from a name picked in the add-by-name box — the binder/deck
   * destinations' fallback, so a typed card takes the same review, commit and undo path. */
  async function startNamedMatch(name: string): Promise<boolean> {
    if (actionsLocked()) return false
    if (match.value && !(await finalizeCurrent())) return false
    clearCurrent()
    // Typed because the camera missed it, so a retry of that capture is not a second copy.
    settleHeld()
    startMatch({ ocrName: name, hint: {}, candidates: [name], name, source: 'manual' })
    return true
  }

  const capturing = useScanCapture({
    game,
    handsFree: computed(() => options.handsFree?.value === true),
    match,
    candidates,
    printing,
    scanProblem,
    copyOffer,
    uncertain,
    seeded,
    resolving,
    finalizing,
    undoing,
    currentSettled,
    commitError,
    printingChosen: () => printingChosen,
    countsEdited: () => countsEdited,
    copyPending: () => !sameCounts(target, seedBase),
    finalizeInFlight: () => finalizeInFlight,
    startMatch,
    addCopy,
    commitCurrent,
    clearProblem,
  })

  /** Reverse a logged write in the place it went to (see each writer's undo). */
  function undo(index: number): Promise<boolean> {
    if (finalizing.value || resolving.value) return Promise.resolve(false)
    if (undoInFlight) return undoInFlight
    const entry: SessionEntry | undefined = log.value[index]
    if (!entry) return Promise.resolve(false)
    undoing.value = true
    undoProblems.value = []
    undoInFlight = (async () => {
      try {
        const result = await targets.undo(entry.receipt)
        undoProblems.value = result.problems
        if (!result.done) {
          commitError.value = true
          commitProblem.value = { code: 'failed', message: "Couldn't undo that change." }
          return false
        }
        removeEntry(entry)
        // Keep the tentative edit (normally +1 scanned copy) while moving its absolute
        // baseline to the count restored by Undo.
        if (entry.receipt.kind === 'holdings') {
          rebaseTentative(entry.card, entry.receipt.previous, entry.receipt.surface)
        }
        clearProblem()
        return true
      } catch {
        undoProblems.value = []
        commitError.value = true
        commitProblem.value = { code: 'failed', message: "Couldn't undo that change." }
        return false
      } finally {
        undoing.value = false
        undoInFlight = null
      }
    })()
    return undoInFlight
  }

  const addedCount = computed(() => log.value.length)

  function loadMorePrintings() {
    if (actionsLocked()) return
    printing.loadMore()
  }

  return {
    // match state
    match,
    prints: printing.prints,
    // The shared visual printing picker's loaded-page filter (v-model) and its filtered
    // view — exposed so the match panel can drive the same PrintingPickerGrid other
    // surfaces use, rather than a bespoke text dropdown.
    printsFilter: printing.printsFilter,
    printsFiltered: printing.printsFiltered,
    printsLoading,
    printsLoadingMore: printing.printsLoadingMore,
    printsError,
    printsTotal: printing.printsTotal,
    printsHasMore: printing.printsHasMore,
    selectedId,
    selectedCard,
    owned,
    target,
    ready,
    advanceReady: currentSettled,
    resolving,
    finalizing,
    undoing,
    ownedError,
    candidates,
    // destination
    destination,
    destinationInfo: targets.info,
    destinationBinder: targets.binder,
    destinationDeck: targets.deck,
    deckSection: targets.deckSection,
    countMode,
    addToCollection,
    // session
    log,
    addedCount,
    scanProblem,
    copyOffer,
    uncertain,
    readOwed: capturing.owed,
    pendingCopies,
    commitError,
    commitProblem,
    undoProblems,
    destinationNotice,
    committing: targets.pending,
    // actions
    handleCapture: capturing.handleCapture,
    commitCurrent,
    finalizeCurrent,
    confirmCurrent,
    discardCurrent,
    selectId,
    setName,
    adjust,
    addAnotherCopy,
    undo,
    logManualEntry,
    retryOwned,
    retryPrintings,
    pickCandidate,
    loadMorePrintings,
    switchDestination,
    approveCollectionAdd,
    declineCollectionAdd,
    startNamedMatch,
  }
}
