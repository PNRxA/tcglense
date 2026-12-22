import type { CardDisplay } from '@/lib/api'
import {
  useApproveCardDisplayPairingMutation,
  useCardDisplayPairingPreviewQuery,
} from '@/composables/cardDisplayQueries'
import { useDevicePairing } from '@/composables/useDevicePairing'
import { CARD_DISPLAY_PAIRING_CODE_NOT_FOUND } from '@/lib/devicePairing'

/** Default name offered for a new card display. */
export const DEFAULT_CARD_DISPLAY_NAME = 'Card display'

// The engine of `/card-displays/pair`: the shared device pairing engine over the card display's
// calls.
export function useCardDisplayPairing() {
  return useDevicePairing<CardDisplay>({
    defaultName: DEFAULT_CARD_DISPLAY_NAME,
    notFoundMessage: CARD_DISPLAY_PAIRING_CODE_NOT_FOUND,
    usePreview: useCardDisplayPairingPreviewQuery,
    useApprove: useApproveCardDisplayPairingMutation,
  })
}
