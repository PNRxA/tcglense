import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { isPairingCodeShaped, normalizePairingCode, type Printer } from '@/lib/api'
import { pairingErrorMessage } from '@/lib/printers'
import { useApprovePairingMutation, usePairingPreviewQuery } from '@/composables/printerQueries'

/** Default name offered for a new printer. */
export const DEFAULT_PRINTER_NAME = 'Token printer'
/** The API's printer-name limit. */
export const MAX_PRINTER_NAME = 40

// The engine of `/printers/pair`: the code comes from `?code=` (the printer's QR) or is typed;
// either way it is normalised (case, dashes, spaces), previewed as soon as it is well-formed,
// and approved under a name. The code is mirrored back into the URL so a reload keeps it.
export function usePrinterPairing() {
  const route = useRoute()
  const router = useRouter()

  const fromQuery = typeof route.query.code === 'string' ? route.query.code : ''
  const input = ref(normalizePairingCode(fromQuery))
  /** The code being previewed — set on submit (or straight from the URL). */
  const code = ref(isPairingCodeShaped(input.value) ? input.value : '')
  const name = ref(DEFAULT_PRINTER_NAME)
  const paired = ref<Printer | null>(null)
  const approveError = ref<string | null>(null)

  const inputShaped = computed(() => isPairingCodeShaped(normalizePairingCode(input.value)))

  const preview = usePairingPreviewQuery(code, () => code.value !== '' && paired.value === null)
  const approve = useApprovePairingMutation()

  const previewError = computed(() =>
    preview.error.value ? pairingErrorMessage(preview.error.value) : null,
  )

  watch(code, (value) => {
    approveError.value = null
    if ((route.query.code ?? '') !== value) {
      void router.replace({ query: { ...route.query, code: value || undefined } })
    }
  })

  /** Use the typed code (the manual-entry form's submit). */
  function submitCode() {
    const normalised = normalizePairingCode(input.value)
    input.value = normalised
    if (isPairingCodeShaped(normalised)) code.value = normalised
  }

  /** Start over with a different code. */
  function clearCode() {
    code.value = ''
    input.value = ''
  }

  const trimmedName = computed(() => name.value.trim())
  const canApprove = computed(
    () =>
      Boolean(preview.data.value) &&
      trimmedName.value.length > 0 &&
      trimmedName.value.length <= MAX_PRINTER_NAME &&
      !approve.isPending.value,
  )

  async function confirm() {
    if (!canApprove.value) return
    approveError.value = null
    try {
      paired.value = await approve.mutateAsync({ code: code.value, name: trimmedName.value })
    } catch (err) {
      approveError.value = pairingErrorMessage(err)
    }
  }

  return {
    input,
    inputShaped,
    code,
    name,
    preview,
    previewError,
    approving: approve.isPending,
    approveError,
    canApprove,
    paired,
    submitCode,
    clearCode,
    confirm,
  }
}
