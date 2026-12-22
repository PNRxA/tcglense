import { ApiError } from '@/lib/api'

// Pairing-error wording shared by every paired-device kind. The only per-kind part is the 404
// (unknown / expired / used code): where a fresh code comes from depends on the device, so each
// kind passes its own sentence (`DevicePairingKind.notFoundMessage`).

/** The life counter's 404: the server never says which of unknown/expired/used it was. */
export const LIFE_DEVICE_PAIRING_CODE_NOT_FOUND =
  'That code wasn’t found or has expired. Codes last about 10 minutes and work once. Get a ' +
  'fresh code from your life-counter device and enter it.'

/** The card display's 404. */
export const CARD_DISPLAY_PAIRING_CODE_NOT_FOUND =
  'That code wasn’t found or has expired. Codes last about 10 minutes and work once. Get a ' +
  'fresh code from your display — wake or restart it — and enter it.'

/** Why a pairing preview/approval failed; `notFound` is the device kind's 404 wording. */
export function devicePairingErrorMessage(error: unknown, notFound: string): string {
  if (error instanceof ApiError) {
    if (error.status === 404) return notFound
    if (error.status === 422) return error.message
    if (error.status === 429) return 'Too many attempts — wait a minute and try again.'
    return error.message || 'Something went wrong. Please try again.'
  }
  return 'Something went wrong. Please try again.'
}
