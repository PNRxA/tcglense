import { computed, ref, shallowRef, toValue, watch, type MaybeRefOrGetter } from 'vue'
import { MAX_PRINT_COPIES, type Printer, type PrintJob } from '@/lib/api'
import type { PrintableCard } from '@/lib/printer/cardContent'
import type { RenderedPrint } from '@/lib/printer/canvas'
import { encodeBase64 } from '@/lib/printer/raster'
import { printErrorMessage } from '@/lib/printers'
import { useCreatePrintJobMutation, usePrinters } from '@/composables/printerQueries'
import { usePrinterPreferencesStore } from '@/stores/printerPreferences'

// The engine behind the print dialog: render the card to its 1-bit raster (once per open — the
// canvas module is loaded on demand so card pages don't carry it), pick a printer (remembering
// the last one), clamp copies, and enqueue. The dialog component stays presentational.

/** Clamp a copies input to the API's 1–10. */
export function clampCopies(value: number): number {
  if (!Number.isFinite(value)) return 1
  return Math.min(MAX_PRINT_COPIES, Math.max(1, Math.round(value)))
}

/** Render a card's print on demand; re-renders when the card changes while active. */
export function useCardPrintRender(
  game: MaybeRefOrGetter<string>,
  card: MaybeRefOrGetter<PrintableCard | null | undefined>,
  active: MaybeRefOrGetter<boolean>,
) {
  const rendered = shallowRef<RenderedPrint | null>(null)
  const rendering = ref(false)
  const error = ref<string | null>(null)
  let renderedKey: string | null = null
  let generation = 0

  async function render(key: string, target: PrintableCard) {
    const mine = ++generation
    rendering.value = true
    error.value = null
    rendered.value = null
    try {
      const { renderCardPrint } = await import('@/lib/printer/canvas')
      const result = await renderCardPrint(toValue(game), target)
      if (mine !== generation) return
      rendered.value = result
      renderedKey = key
    } catch (err) {
      if (mine !== generation) return
      error.value = err instanceof Error ? err.message : 'Could not prepare the print.'
      renderedKey = null
    } finally {
      if (mine === generation) rendering.value = false
    }
  }

  watch(
    () => {
      const target = toValue(card)
      return toValue(active) && target ? `${toValue(game)}/${target.id}` : null
    },
    (key) => {
      const target = toValue(card)
      if (key && target && key !== renderedKey) void render(key, target)
    },
    { immediate: true },
  )

  return { rendered, rendering, error }
}

/** Printer choice + enqueue, shared by the card dialog. */
export function usePrintSubmit() {
  const { printers, query: printersQuery } = usePrinters()
  const prefs = usePrinterPreferencesStore()
  const create = useCreatePrintJobMutation()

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
  const queued = ref<PrintJob | null>(null)
  const submitError = ref<string | null>(null)
  // Set synchronously on entry, so a second submit in the same tick (before the mutation
  // reports pending) is refused too.
  let inFlight = false

  function reset() {
    queued.value = null
    submitError.value = null
    copies.value = 1
    create.reset()
  }

  /**
   * Enqueue one job. A no-op while a submit is in flight or once a job is queued (until
   * `reset`): after queueing, the dialog's form keeps a text field, so Enter would otherwise
   * re-submit and print a duplicate.
   */
  async function submit(print: RenderedPrint, cardId: string | null) {
    const target = printer.value
    if (!target || inFlight || create.isPending.value || queued.value) return
    inFlight = true
    submitError.value = null
    try {
      queued.value = await create.mutateAsync({
        printerId: target.id,
        body: {
          title: print.title,
          ...(cardId ? { card_id: cardId } : {}),
          width: print.raster.width,
          height: print.raster.height,
          copies: clampCopies(copies.value),
          raster: encodeBase64(print.raster.bytes),
        },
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
    submitting: create.isPending,
    submit,
    reset,
  }
}

/** The management page's test print for one printer: render the pattern, enqueue it. */
export function useTestPrint() {
  const create = useCreatePrintJobMutation()
  const sending = ref(false)
  const error = ref<string | null>(null)
  const sentTo = ref<number | null>(null)

  async function send(printer: Printer) {
    sending.value = true
    error.value = null
    sentTo.value = null
    try {
      const { renderTestPrint } = await import('@/lib/printer/canvas')
      const when = new Date().toLocaleString(undefined, {
        dateStyle: 'medium',
        timeStyle: 'short',
      })
      const print = await renderTestPrint({ printerName: printer.name, when })
      await create.mutateAsync({
        printerId: printer.id,
        body: {
          title: print.title,
          width: print.raster.width,
          height: print.raster.height,
          copies: 1,
          raster: encodeBase64(print.raster.bytes),
        },
      })
      sentTo.value = printer.id
    } catch (err) {
      error.value = printErrorMessage(err)
    } finally {
      sending.value = false
    }
  }

  return { send, sending, error, sentTo }
}
