import { computed, ref } from 'vue'
import { usePrinters } from '@/composables/printerQueries'
import { usePrintAssistantEnabled } from '@/composables/usePublicConfig'

/**
 * A page's way into the print assistant: whether to offer it — signed in, switched on here and
 * with a printer to print on, like the card's Print button — and its dialog's open state.
 * `opened` stays true from the first open, so the dialog's code loads only when asked for.
 */
export function usePrintAssistantEntry() {
  const enabled = usePrintAssistantEnabled()
  const { hasPrinters } = usePrinters()
  const available = computed(() => enabled.value && hasPrinters.value)
  const open = ref(false)
  const opened = ref(false)

  function show() {
    opened.value = true
    open.value = true
  }

  return { available, open, opened, show }
}
