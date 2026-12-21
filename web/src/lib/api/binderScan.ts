import { request } from './client'
import type { PlaceBinderCardsRequest, PlaceBinderCardsResponse } from './generated'

// The scan page's binder placement: the same `POST /api/binders/{game}/{id}/cards` as
// `placeBinderCards` (`binders.ts`), but carrying the whole request body so the scanner can
// send `reserved_only` ("only fill reserved gaps": a card with no gap reserved for it is a
// `422` with `code: "no_reserved_gap"` instead of taking a free slot) beside
// `add_to_collection` (sent only after the user's explicit yes).

/** The stable `ApiError.code` of a `reserved_only` placement with no gap waiting for it. */
export const BINDER_NO_RESERVED_GAP = 'no_reserved_gap'

/** Place copies (position-less items: the server picks each slot — its reserved gap first,
 * else the lowest free slot), all or nothing. */
export function placeBinderCardsWith(
  token: string,
  game: string,
  binderId: number,
  body: PlaceBinderCardsRequest,
): Promise<PlaceBinderCardsResponse> {
  return request<PlaceBinderCardsResponse>(
    `/api/binders/${encodeURIComponent(game)}/${binderId}/cards`,
    { method: 'POST', body, token },
  )
}
