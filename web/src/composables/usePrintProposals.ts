import { computed, ref } from 'vue'
import { onlineManager } from '@tanstack/vue-query'
import { ApiError, type PrintProposal } from '@/lib/api'
import { printErrorMessage, printMayHaveQueued } from '@/lib/printers'
import {
  usePrintCardMutation,
  usePrinters,
  usePrintSlipMutation,
} from '@/composables/printerQueries'
import { clampCopies } from '@/composables/usePrintCard'
import { useDeviceChoice } from '@/composables/useDeviceChoice'
import { usePrinterPreferencesStore } from '@/stores/printerPreferences'

// The print assistant's proposals once they are the user's to confirm: edit the copies, drop
// one, then queue what is left through the ordinary card and slip prints, one after the other.
// Paper can't be undone, so nothing is ever sent twice: a sent print is done, and one whose
// request got no clear answer is left alone rather than retried. Nor is anything sent late:
// offline, a print fails instead of waiting for the connection.

/** `unsure`: no clear answer, so it may be in the queue already. */
export type ProposalStatus = 'ready' | 'sending' | 'sent' | 'failed' | 'unsure'

export interface ProposalItem {
  key: number
  proposal: PrintProposal
  copies: number
  status: ProposalStatus
  error: string | null
}

export const UNSURE_MESSAGE =
  'No answer, so it may already be printing. Check the printer’s queue before asking for it again.'

export const OFFLINE_MESSAGE = 'You are offline, so this was not sent. Try again once you are back.'

export function usePrintProposals(game: () => string) {
  const { printers, query } = usePrinters()
  const prefs = usePrinterPreferencesStore()
  const { device: printer, selectedId } = useDeviceChoice(printers, () => prefs.lastPrinterId)
  const printCard = usePrintCardMutation()
  const printSlip = usePrintSlipMutation()

  const items = ref<ProposalItem[]>([])
  const printing = ref(false)
  let nextKey = 0

  const waiting = (item: ProposalItem) => item.status === 'ready' || item.status === 'failed'
  const canPrint = computed(
    () => Boolean(printer.value) && !printing.value && items.value.some(waiting),
  )

  /** Replace the list (refused while it is being sent). */
  function replace(proposals: PrintProposal[]) {
    if (printing.value) return
    items.value = proposals.map((proposal) => ({
      key: (nextKey += 1),
      proposal,
      copies: clampCopies(proposal.copies),
      status: 'ready',
      error: null,
    }))
  }

  function remove(key: number) {
    items.value = items.value.filter((item) => item.key !== key || item.status === 'sending')
  }

  function send(item: ProposalItem, printerId: number) {
    const { copies } = item
    return item.proposal.kind === 'card'
      ? printCard.mutateAsync({ printerId, game: game(), cardId: item.proposal.card.id, copies })
      : printSlip.mutateAsync({ printerId, slip: item.proposal.slip, copies })
  }

  /** Queue everything not sent yet, in order. A second call while one runs does nothing. */
  async function print() {
    const target = printer.value
    if (!target || printing.value) return
    printing.value = true
    try {
      const tried = new Set<number>()
      // Looked up afresh each time: a print still waiting can be removed meanwhile.
      const next = () => items.value.find((item) => waiting(item) && !tried.has(item.key))
      for (let item = next(); item; item = next()) {
        tried.add(item.key)
        // Checked for each one: the connection can go halfway through the list.
        if (!onlineManager.isOnline()) {
          item.status = 'failed'
          item.error = OFFLINE_MESSAGE
          break
        }
        // Stored, so the row says how many went out (an emptied field sends one).
        item.copies = clampCopies(item.copies)
        item.status = 'sending'
        item.error = null
        try {
          await send(item, target.id)
          item.status = 'sent'
          prefs.remember(target.id)
        } catch (err) {
          const unsure = printMayHaveQueued(err)
          item.status = unsure ? 'unsure' : 'failed'
          item.error = unsure ? UNSURE_MESSAGE : printErrorMessage(err)
          // The rest would be refused the same way; they stay ready for the next try.
          if (err instanceof ApiError && (err.status === 401 || err.status === 429)) break
        }
      }
    } finally {
      printing.value = false
    }
  }

  /** Ask again which printers are online. */
  function refreshPrinters() {
    void query.refetch()
  }

  return {
    items,
    printers,
    printer,
    selectedId,
    printing,
    canPrint,
    replace,
    remove,
    print,
    refreshPrinters,
  }
}
