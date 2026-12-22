import { computed, onBeforeUnmount, ref, watch, type Ref } from 'vue'
import type { SessionEntry } from '@/composables/scan/useScanLog'
import type { ScanCommitProblem } from '@/composables/useScanSession'
import type { ScanMatch } from '@/composables/scan/useScanPrinting'
import type { ScanDestinationInfo } from '@/composables/scan/types'
import { heldReadCopy, scanProblemHint, type ScanProblemCode } from '@/composables/scan/scanProblem'
import type { Card } from '@/lib/api'

// The scan page's status wording — the camera's hint line, the busy label, the capture
// button's label and the transient "Added X to <destination>" — derived from the session state
// in one place, so the view only lays it out. The copy never says "collection" when the session
// writes elsewhere: every sentence that names the place reads it off the destination.

export interface ScanStatusInput {
  game: Ref<string>
  log: Ref<SessionEntry[]>
  addedCount: Ref<number>
  match: Ref<ScanMatch | null>
  destination: Ref<ScanDestinationInfo>
  advanceReady: Ref<boolean>
  cardDetected: Ref<boolean>
  processing: Ref<boolean>
  finalizing: Ref<boolean>
  stopping: Ref<boolean>
  undoing: Ref<boolean>
  resolving: Ref<boolean>
  captureRejected: Ref<boolean>
  commitProblem: Ref<ScanCommitProblem | null>
  ownedError: Ref<boolean>
  /** Why the last capture found no card. */
  scanProblem: Ref<ScanProblemCode | null>
  /** The printing on screen — named, so a card can be checked without leaving the camera. */
  selectedCard: Ref<Card | null>
  /** Copies the next commit adds. */
  pendingCopies: Ref<number>
  /** The last scan was the card on screen again and counted nothing. */
  copyOffered: Ref<boolean>
  handsFree: Ref<boolean>
  /** The match on screen is too close to call and the user hasn't checked it. */
  uncertain: Ref<boolean>
  /** The card in view was captured but waits for the one on screen (`useAutoCapture`). */
  held: Readonly<Ref<boolean>>
  /** The match's printings failed to load and none is selected. */
  printsError: Ref<boolean>
}

export function useScanStatusCopy(input: ScanStatusInput) {
  const successMessage = ref<string | null>(null)
  let successTimer: number | null = null
  function clearTimer() {
    if (successTimer !== null) window.clearTimeout(successTimer)
    successTimer = null
  }
  watch(input.addedCount, (count, previous) => {
    if (count < previous) {
      clearTimer()
      successMessage.value = null
      return
    }
    if (count === previous) return
    const top = input.log.value[0]
    const added = top
      ? top.quantity - top.previous.quantity + (top.foil_quantity - top.previous.foil_quantity)
      : 1
    const name = (added > 1 ? `${added} copies of ` : '') + (top?.card.name ?? 'Card')
    const where = top?.destination.phrase ?? input.destination.value.phrase
    const cards = `${count} ${count === 1 ? 'card' : 'cards'} added this session.`
    successMessage.value = `Added ${name} to ${where}. ${cards}`
    clearTimer()
    successTimer = window.setTimeout(() => {
      successMessage.value = null
      successTimer = null
    }, 2500)
  })
  onBeforeUnmount(clearTimer)

  const activityLabel = computed(() => {
    if (input.finalizing.value || input.stopping.value) return 'Saving the final card…'
    if (input.undoing.value) return 'Updating the session…'
    if (input.resolving.value) return 'Matching the card…'
    return 'Scanning the card…'
  })

  /** "Sol Ring (C21 #263), 2 copies" — the match as the camera's status line names it. */
  const matchLabel = computed(() => {
    const match = input.match.value
    if (!match) return ''
    const card = input.selectedCard.value
    const printing = card ? ` (${card.set_code.toUpperCase()} #${card.collector_number})` : ''
    const copies = input.pendingCopies.value
    return match.name + printing + (copies > 1 ? `, ${copies} copies` : '')
  })

  const statusHint = computed(() => {
    if (input.processing.value) return activityLabel.value
    if (input.captureRejected.value) {
      return 'Keep the whole card inside the guide and hold it still, then try again.'
    }
    const problem = input.commitProblem.value
    // Only a transport/server failure is a connection problem; a refusal says its reason.
    if (problem?.code === 'failed') return `${problem.message} Check your connection and retry.`
    if (problem?.code === 'refused') {
      return `${problem.message} Discard it or choose another destination.`
    }
    if (problem) return problem.message
    if (input.ownedError.value) return "Couldn't load the count for this printing."
    const match = input.match.value
    if (match && input.printsError.value) {
      return `Couldn't load the printings of ${match.name}. Open the review to retry or discard it.`
    }
    if (input.scanProblem.value === 'uncertain') return heldReadCopy(input.held.value).hint
    if (input.scanProblem.value) {
      return scanProblemHint(input.scanProblem.value, input.handsFree.value)
    }
    if (match && input.advanceReady.value && !input.selectedCard.value) {
      return `No printings found for ${match.name}, so it won't be added. Discard it or add it by name.`
    }
    if (match && input.uncertain.value) {
      const next = input.handsFree.value ? ', then add or discard it to go on' : ''
      return `Not sure about this one: ${matchLabel.value}. Check the match${next}.`
    }
    if (match && input.copyOffered.value) {
      return `Same card again: ${matchLabel.value}. Not counted twice.`
    }
    // Hands-free, the previous card's "Added" would hide the one that replaced it, and the
    // status line is where the user checks what was recognised.
    if (match && input.handsFree.value) {
      if (!input.advanceReady.value) return `${match.name}. Finding the printing…`
      if (input.held.value) {
        return `${matchLabel.value}. Add or discard it, and the card in view is scanned next.`
      }
      const copies = input.pendingCopies.value
      if (copies === 0) return `${matchLabel.value}. No copies to add. Show the next card.`
      return `${matchLabel.value}. Show the next card to add ${copies > 1 ? 'them' : 'it'}.`
    }
    if (successMessage.value) return successMessage.value
    if (match && !input.advanceReady.value) return 'Finishing the current match…'
    if (match)
      return `Review ${matchLabel.value}, or add it to ${input.destination.value.phrase} and scan the next card.`
    if (input.handsFree.value) {
      return input.cardDetected.value
        ? 'Hold a new card still to scan it.'
        : 'Show one flat card inside the guide. It scans by itself.'
    }
    if (input.cardDetected.value) return 'Card locked on — ready to scan.'
    return 'Fit one flat card inside the guide with space around every edge.'
  })

  const captureLabel = computed(() => {
    if (input.match.value && !input.advanceReady.value) return 'Finishing match…'
    return input.match.value ? 'Add & scan next' : 'Scan card'
  })

  // The review panel's confirm button names the write it makes.
  const confirmLabel = computed(() => {
    switch (input.destination.value.key.kind) {
      case 'collection':
        return 'Add card'
      case 'wishlist':
        return 'Add to wish list'
      case 'binder':
        return 'Place in binder'
      case 'deck':
        return 'Add to deck'
    }
  })

  // Scan sits under the place it writes to.
  const breadcrumbs = computed(() => {
    const info = input.destination.value
    const g = encodeURIComponent(input.game.value)
    const parent = (() => {
      switch (info.key.kind) {
        case 'collection':
          return { label: 'Collection', to: '/collection' }
        case 'wishlist':
          return { label: 'Wish list', to: '/wishlist' }
        case 'binder':
          return { label: info.name, to: `/binders/${g}/${info.key.binderId}` }
        case 'deck':
          return { label: info.name, to: `/decks/${g}/${info.key.deckId}` }
      }
    })()
    return [parent, { label: 'Scan' }]
  })

  return { successMessage, activityLabel, statusHint, captureLabel, confirmLabel, breadcrumbs }
}
