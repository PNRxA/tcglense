import {
  ApiError,
  CARD_DISPLAY_NO_IMAGE,
  type CardDisplay,
  type CardDisplayPanel,
  type CardFace,
} from '@/lib/api'
import { MUTED_CHIP, timeAgo, type StatusChip } from '@/lib/devices'

// Presentation rules for the card-display pages — pure, so they're unit-tested apart from the
// components. A healthy display sleeps between check-ins, so nothing here ever says "offline":
// what matters is whether it has shown the card it was last sent.

/**
 * Where a display's current card is: `empty` (nothing to show), `waiting` (sent, the display
 * hasn't woken for it yet), `shown` (on screen), `failed` (it woke and couldn't show it).
 * `shown` reports on a version, so a report on an older one means the current card is waiting.
 */
export type CardDisplayStatus = 'empty' | 'waiting' | 'shown' | 'failed'

export function cardDisplayStatus(
  display: Pick<CardDisplay, 'current' | 'shown'>,
): CardDisplayStatus {
  const { current, shown } = display
  if (!current) return 'empty'
  if (shown?.version !== current.version) return 'waiting'
  return shown.status === 'shown' ? 'shown' : 'failed'
}

export const CARD_DISPLAY_CHIPS: Readonly<Record<CardDisplayStatus, StatusChip>> = {
  empty: { label: 'Nothing to show', classes: MUTED_CHIP },
  waiting: { label: 'Waiting to wake', classes: 'bg-info/15 text-info' },
  shown: { label: 'On screen', classes: 'bg-success/15 text-success' },
  failed: { label: 'Couldn’t show it', classes: 'bg-destructive/15 text-destructive' },
}

/** "Last seen 5 min ago · battery 80%" (never "offline": a display mostly sleeps). */
export function displaySeenLine(
  display: Pick<CardDisplay, 'last_seen_at' | 'battery_percent'>,
  now?: number,
): string {
  const ago = timeAgo(display.last_seen_at, now)
  const seen = ago ? `Last seen ${ago}` : 'Hasn’t checked in yet'
  return display.battery_percent === null ? seen : `${seen} · battery ${display.battery_percent}%`
}

/** "480 × 800, black and white" — the panel as held upright, or null before the first check-in. */
export function panelLine(panel: CardDisplayPanel | null): string | null {
  if (!panel) return null
  const quarterTurn = panel.rotation === 90 || panel.rotation === 270
  const [width, height] = quarterTurn ? [panel.height, panel.width] : [panel.width, panel.height]
  return `${width} × ${height}, ${panel.bits === 1 ? 'black and white' : `${1 << panel.bits} greys`}`
}

/** The face picker's label ("Front — Delver of Secrets"). */
export function faceLabel(face: Pick<CardFace, 'name'>, index: number): string {
  const side = index === 0 ? 'Front' : index === 1 ? 'Back' : `Face ${index + 1}`
  return face.name ? `${side} — ${face.name}` : side
}

const NO_IMAGE = 'There’s no image for this card yet, so a display can’t show it.'

/** Whether an error means this card can never be shown as asked (so sending is pointless),
 *  rather than "not just now". */
export function isDisplayRefusal(error: unknown): boolean {
  return error instanceof ApiError && (error.status === 422 || error.status === 404)
}

/** Why sending (or clearing) failed, in words a person can act on. */
export function displaySendErrorMessage(error: unknown): string {
  if (error instanceof ApiError) {
    if (error.code === CARD_DISPLAY_NO_IMAGE) return NO_IMAGE
    if (error.status === 404) {
      return 'That display is no longer paired with your account, or the card is no longer in the catalog.'
    }
    if (error.status === 429) return 'Too many requests — wait a moment and try again.'
    if (error.status === 401) return 'Your session expired. Sign in again.'
    if (error.message) return error.message
  }
  return 'Could not reach the server. Please try again.'
}

/** Why the preview could not be made (503: the card's image can't be fetched just now). */
export function displayPreviewErrorMessage(error: unknown): string {
  if (error instanceof ApiError) {
    if (error.code === CARD_DISPLAY_NO_IMAGE) return NO_IMAGE
    if (error.status === 404) return 'This card can’t be previewed on that display.'
    if (error.status === 422) return error.message
    if (error.status === 429) return 'Too many previews — wait a moment and try again.'
    if (error.status === 401) return 'Your session expired. Sign in again.'
    if (error.status === 503) return 'The card’s image isn’t available just now.'
  }
  return 'Could not prepare the preview.'
}
