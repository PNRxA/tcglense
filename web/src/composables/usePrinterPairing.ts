import type { Printer } from '@/lib/api'
import { useApprovePairingMutation, usePairingPreviewQuery } from '@/composables/printerQueries'
import { MAX_DEVICE_NAME, useDevicePairing } from '@/composables/useDevicePairing'
import { PAIRING_CODE_NOT_FOUND } from '@/lib/printers'

/** Default name offered for a new printer. */
export const DEFAULT_PRINTER_NAME = 'Token printer'
/** The API's printer-name limit (the shared device-name limit). */
export const MAX_PRINTER_NAME = MAX_DEVICE_NAME

// The engine of `/printers/pair`: the shared device pairing engine over the printer's calls.
export function usePrinterPairing() {
  return useDevicePairing<Printer>({
    defaultName: DEFAULT_PRINTER_NAME,
    notFoundMessage: PAIRING_CODE_NOT_FOUND,
    usePreview: usePairingPreviewQuery,
    useApprove: useApprovePairingMutation,
  })
}
