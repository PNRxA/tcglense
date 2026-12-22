import { request } from './client'
import { makePairedDeviceApi } from './devicePairing'
import type {
  CardDisplayInfo,
  CardDisplayList,
  CardDisplayPreview,
  SendDisplayCardRequest,
} from './generated'

// ---------- Card displays (per-user) ----------
//
// A user pairs an e-paper display with their account by approving the code it shows
// (`/card-displays/pair`), then sends it a card: the display holds one current card (latest
// wins, no queue) and picks it up when it next wakes. The server renders the raster for the
// panel the display described; the SPA only paints the preview it gets back. The whole surface
// exists only when the server runs with `CARD_DISPLAYS_ENABLED` (`card_displays_enabled` in
// `/api/config`; off = every route 404s). Session-only, sending included.

export type {
  CardDisplayCurrent,
  CardDisplayInfo,
  CardDisplayList,
  CardDisplayPanel,
  CardDisplayPreview,
  CardDisplayShown,
  SendDisplayCardRequest,
} from './generated'

/** The SPA's name for a paired card display. */
export type CardDisplay = CardDisplayInfo

/** Most card displays one account may pair (a further approval is a 422). */
export const MAX_CARD_DISPLAYS = 12
/** The stable `ApiError.code` of a send/preview for a card (or face) with no image. */
export const CARD_DISPLAY_NO_IMAGE = 'no_image'

const device = makePairedDeviceApi<CardDisplay>('/api/card-displays')

/** What a display's pairing code would pair (generic 404 when unknown / expired / used). */
export const previewCardDisplayPairing = device.previewPairing

/** Approve a display's pairing code under a name; resolves to the new display. */
export const approveCardDisplayPairing = device.approvePairing

/** Rename a display. */
export const renameCardDisplay = device.rename

/** Unpair a display: its credential dies at once and its current card goes with it. */
export const unpairCardDisplay = device.unpair

/** The signed-in user's paired displays, oldest first. */
export function listCardDisplays(token: string): Promise<CardDisplayList> {
  return request<CardDisplayList>('/api/card-displays', { token })
}

/** Make this the display's card, replacing whatever it had. 422 `no_image` for a card (or
 *  face) without an image of its own. */
export function sendDisplayCard(
  token: string,
  displayId: number,
  body: SendDisplayCardRequest,
): Promise<CardDisplay> {
  return request<CardDisplay>(`/api/card-displays/${displayId}/card`, {
    method: 'PUT',
    token,
    body,
  })
}

/** Leave the display with nothing to show (idempotent). */
export function clearDisplayCard(token: string, displayId: number): Promise<CardDisplay> {
  return request<CardDisplay>(`/api/card-displays/${displayId}/card`, { method: 'DELETE', token })
}

/** Exactly the raster this display would get for a card. Sends nothing. 503 when the card's
 *  image can't be fetched just now. */
export function previewDisplayCard(
  token: string,
  displayId: number,
  card: { game: string; cardId: string; face: number },
): Promise<CardDisplayPreview> {
  const params = new URLSearchParams({
    game: card.game,
    card_id: card.cardId,
    face: String(card.face),
  })
  return request<CardDisplayPreview>(`/api/card-displays/${displayId}/preview?${params}`, {
    token,
  })
}
