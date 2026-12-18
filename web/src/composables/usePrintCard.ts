import { computed, ref } from 'vue'
import { MAX_PRINT_COPIES, type Printer, type PrintCardResponse } from '@/lib/api'
import { printErrorMessage } from '@/lib/printers'
import {
  usePrintCardMutation,
  usePrinters,
  useTestPrintMutation,
} from '@/composables/printerQueries'
import { usePrinterPreferencesStore } from '@/stores/printerPreferences'

// The engines behind the print dialog and the test print. The server renders every print
// (`POST /api/printers/{id}/print`, `…/test-print`); these pick a printer (remembering the last
// one), clamp copies and queue. The dialog's preview is `usePrintPreviewQuery`.

/** Clamp a copies input to the API's 1–10. */
export function clampCopies(value: number): number {
  if (!Number.isFinite(value)) return 1
  return Math.min(MAX_PRINT_COPIES, Math.max(1, Math.round(value)))
}

/** Printer choice + queueing a card print, for the card dialog. */
export function usePrintSubmit() {
  const { printers, query: printersQuery } = usePrinters()
  const prefs = usePrinterPreferencesStore()
  const print = usePrintCardMutation()

  const chosenId = ref<number | null>(null)
  /** The selected printer: the explicit choice, else the remembered one, else the first. */
  const printer = computed<Printer | null>(() => {
    const list = printers.value
    return (
      list.find((p) => p.id === chosenId.value) ??
      list.find((p) => p.id === prefs.lastPrinterId) ??
      list[0] ??
      null
    )
  })
  const selectedId = computed({
    get: () => (printer.value ? String(printer.value.id) : ''),
    set: (value: string) => {
      chosenId.value = Number(value) || null
    },
  })

  const copies = ref(1)
  const queued = ref<PrintCardResponse | null>(null)
  const submitError = ref<string | null>(null)
  // Set synchronously on entry, so a second submit in the same tick (before the mutation
  // reports pending) is refused too.
  let inFlight = false

  function reset() {
    queued.value = null
    submitError.value = null
    copies.value = 1
    print.reset()
  }

  /**
   * Queue one card print. A no-op while a submit is in flight or once a job is queued (until
   * `reset`): after queueing, the dialog's form keeps a text field, so Enter would otherwise
   * re-submit and print a duplicate.
   */
  async function submit(game: string, cardId: string) {
    const target = printer.value
    if (!target || inFlight || print.isPending.value || queued.value) return
    inFlight = true
    submitError.value = null
    try {
      queued.value = await print.mutateAsync({
        printerId: target.id,
        game,
        cardId,
        copies: clampCopies(copies.value),
      })
      prefs.remember(target.id)
    } catch (err) {
      submitError.value = printErrorMessage(err)
    } finally {
      inFlight = false
    }
  }

  return {
    printers,
    printersQuery,
    printer,
    selectedId,
    copies,
    queued,
    submitError,
    submitting: print.isPending,
    submit,
    reset,
  }
}

/** The management page's test print for one printer (the server renders the pattern). */
export function useTestPrint() {
  const create = useTestPrintMutation()
  const sending = ref(false)
  const error = ref<string | null>(null)
  const sentTo = ref<number | null>(null)

  async function send(printer: Printer) {
    sending.value = true
    error.value = null
    sentTo.value = null
    try {
      await create.mutateAsync(printer.id)
      sentTo.value = printer.id
    } catch (err) {
      error.value = printErrorMessage(err)
    } finally {
      sending.value = false
    }
  }

  return { send, sending, error, sentTo }
}
