import { computed, toValue, type MaybeRefOrGetter } from 'vue'
import { useQueryClient, type Query } from '@tanstack/vue-query'
import {
  approveCardDisplayPairing,
  clearDisplayCard,
  listCardDisplays,
  previewCardDisplayPairing,
  previewDisplayCard,
  renameCardDisplay,
  sendDisplayCard,
  unpairCardDisplay,
  type ApiError,
  type CardDisplay,
  type CardDisplayList,
  type CardDisplayPreview,
} from '@/lib/api'
import { cardDisplayStatus } from '@/lib/cardDisplays'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'
import { makePairedDeviceQueries } from '@/composables/pairedDeviceQueries'
import { useCardDisplaysEnabled } from '@/composables/usePublicConfig'

// ---------- Card-display query + mutation composables ----------
//
// The printers' twin (`printerQueries.ts`) over `/api/card-displays`: every read is gated by the
// session and by `card_displays_enabled` (with the feature off the routes don't exist), keys
// head-start with `card-displays` and carry `meta.authed` through `useAuthedQuery`.

const CARD_DISPLAYS_KEY = ['card-displays'] as const

/** How often the management page looks while a sent card isn't on screen yet, and otherwise.
 *  (A hidden tab never refetches — `refetchIntervalInBackground` is off by default.) */
const PENDING_POLL_MS = 8_000
const IDLE_POLL_MS = 30_000

/** The management page's poll: gently faster while any display still has a card to pick up. */
export function displaysPollInterval(displays: readonly CardDisplay[] | undefined): number {
  return displays?.some((display) => cardDisplayStatus(display) === 'waiting')
    ? PENDING_POLL_MS
    : IDLE_POLL_MS
}

/**
 * The signed-in user's paired displays. `poll` keeps the on-screen / last-seen state current
 * (the management page); elsewhere the list changes only through this app's own mutations.
 */
export function useCardDisplaysQuery(opts: { poll?: boolean } = {}) {
  const enabled = useCardDisplaysEnabled()
  const options = {
    queryKey: CARD_DISPLAYS_KEY,
    queryFn: (token: string) => listCardDisplays(token),
    staleTime: 30_000,
    enabled,
    refetchInterval: opts.poll
      ? (query: Query<CardDisplayList, ApiError>) =>
          displaysPollInterval(query.state.data?.displays)
      : (false as const),
  }
  return useAuthedQuery<CardDisplayList>(options)
}

/** The paired displays as a list; `hasDisplays` gates "Send to display" (false while the
 *  feature is off, signed out or still loading, so the button never flashes in and out). */
export function useCardDisplays(opts: { poll?: boolean } = {}) {
  const cardDisplaysEnabled = useCardDisplaysEnabled()
  const query = useCardDisplaysQuery(opts)
  const displays = computed<CardDisplay[]>(() => query.data.value?.displays ?? [])
  const hasDisplays = computed(() => cardDisplaysEnabled.value && displays.value.length > 0)
  return { query, displays, hasDisplays, cardDisplaysEnabled }
}

/** One card on one display: what a preview is of. */
export interface DisplayPreviewTarget {
  display: Pick<CardDisplay, 'id' | 'panel'>
  game: string
  cardId: string
  face: number
}

/**
 * Exactly the raster the display would get for a card. Keyed on the panel too (the display
 * may describe another one later) and on the card rather than its version, so sending a card
 * just previewed doesn't render it again. No retry: a 422 is the answer, and a 503 (the image
 * can't be fetched just now) is retried by hand.
 */
export function useDisplayPreviewQuery(
  target: MaybeRefOrGetter<DisplayPreviewTarget | null>,
  enabled: MaybeRefOrGetter<boolean> = true,
) {
  const cardDisplaysEnabled = useCardDisplaysEnabled()
  const key = computed(() => {
    const value = toValue(target)
    if (!value) return null
    const { display, game, cardId, face } = value
    return { displayId: display.id, panel: display.panel, game, cardId, face }
  })
  const options = {
    queryKey: [...CARD_DISPLAYS_KEY, 'preview', key] as const,
    queryFn: (token: string) => previewDisplayCard(token, key.value!.displayId, key.value!),
    staleTime: 10 * 60_000,
    retry: false,
    refetchOnWindowFocus: false,
    enabled: computed(() => cardDisplaysEnabled.value && toValue(enabled) && key.value !== null),
  }
  return useAuthedQuery<CardDisplayPreview>(options)
}

// ----- Mutations -----

const device = makePairedDeviceQueries<CardDisplay>({
  listKey: CARD_DISPLAYS_KEY,
  pairingKey: 'card-display-pairing',
  useEnabled: useCardDisplaysEnabled,
  api: {
    previewPairing: previewCardDisplayPairing,
    approvePairing: approveCardDisplayPairing,
    rename: renameCardDisplay,
    unpair: unpairCardDisplay,
  },
})

/** The pairing, rename and unpair hooks every device kind shares. */
export const useCardDisplayPairingPreviewQuery = device.usePairingPreview
export const useApproveCardDisplayPairingMutation = device.useApprove
export const useRenameCardDisplayMutation = device.useRename
export const useUnpairCardDisplayMutation = device.useUnpair

export interface SendDisplayCardVars {
  displayId: number
  game: string
  cardId: string
  face: number
}

/** Make a card the display's current one (latest wins). */
export function useSendDisplayCardMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: SendDisplayCardVars) =>
      sendDisplayCard(token, vars.displayId, {
        game: vars.game,
        card_id: vars.cardId,
        face: vars.face,
      }),
    onSettled: () => qc.invalidateQueries({ queryKey: CARD_DISPLAYS_KEY, exact: true }),
  }
  return useAuthedMutation<CardDisplay, SendDisplayCardVars>(options)
}

/** Leave a display with nothing to show. */
export function useClearDisplayCardMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, displayId: number) => clearDisplayCard(token, displayId),
    onSettled: () => qc.invalidateQueries({ queryKey: CARD_DISPLAYS_KEY, exact: true }),
  }
  return useAuthedMutation<CardDisplay, number>(options)
}
