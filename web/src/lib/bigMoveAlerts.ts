import type { AlertChannels, SetAlertChannelsRequest } from '@/lib/api'

// Big-move alerts: the collection-wide opt-in on the user's alert-channels row — one digest
// when a card they own (collection singles only) moves by at least `percent` over a window.
// The bounds mirror the server's one vocabulary (`api/src/move_alerts/settings.rs`); the
// server stays the judge (an out-of-range value there is a 422), these only answer early.

export const BIG_MOVE_MIN_PERCENT = 5
export const BIG_MOVE_MAX_PERCENT = 1000
/**
 * The largest threshold for drops (`MAX_DOWN_PERCENT`): a drop to a price above zero is under
 * 100%, so a higher one could never fire. Rises (and "either way") keep the full range.
 */
export const BIG_MOVE_MAX_DOWN_PERCENT = 99
/** The floor's cap in whole dollars (the price-alert threshold cap, `MAX_THRESHOLD_CENTS`). */
export const BIG_MOVE_MAX_MIN_PRICE = 1_000_000

export type BigMoveDirection = 'up' | 'down' | 'both'

export const BIG_MOVE_WINDOWS: { value: string; label: string }[] = [
  { value: '1', label: '1 day' },
  { value: '7', label: '7 days' },
  { value: '30', label: '30 days' },
]

export const BIG_MOVE_DIRECTIONS: { value: BigMoveDirection; label: string }[] = [
  { value: 'up', label: 'Rises' },
  { value: 'down', label: 'Drops' },
  { value: 'both', label: 'Either way' },
]

/** The card's form state. Text fields stay strings (what the inputs hold) until submitted. */
export interface BigMoveForm {
  enabled: boolean
  percent: string
  windowDays: string
  direction: BigMoveDirection
  minPrice: string
}

export interface BigMoveErrors {
  percent?: string
  minPrice?: string
}

function asDirection(value: string): BigMoveDirection {
  return value === 'down' || value === 'both' ? value : 'up'
}

/** The form seeded from the saved settings. */
export function bigMoveFormFrom(channels: AlertChannels): BigMoveForm {
  return {
    enabled: channels.collection_move_enabled,
    percent: String(channels.collection_move_percent),
    windowDays: String(channels.collection_move_window_days),
    direction: asDirection(channels.collection_move_direction),
    minPrice: channels.collection_move_min_price,
  }
}

/**
 * A key over the saved big-move settings only, so the card re-seeds its form when *these*
 * change (its own save, another tab) and not when the channels card saves a webhook.
 */
export function bigMoveSettingsKey(channels: AlertChannels | undefined): string {
  if (!channels) return ''
  return [
    channels.collection_move_enabled,
    channels.collection_move_percent,
    channels.collection_move_window_days,
    channels.collection_move_min_price,
    channels.collection_move_direction,
  ].join('|')
}

const WHOLE_NUMBER = /^\d+$/
// Dollars with at most two decimals (`2`, `2.5`, `2.50`, `.75`).
const DOLLARS = /^(\d+(\.\d{0,2})?|\.\d{1,2})$/

/** The highest threshold `direction` can ever reach. */
export function bigMoveMaxPercent(direction: BigMoveDirection): number {
  return direction === 'down' ? BIG_MOVE_MAX_DOWN_PERCENT : BIG_MOVE_MAX_PERCENT
}

/** Inline validation mirroring the server's bounds; an empty object means it can be saved. */
export function validateBigMove(form: BigMoveForm): BigMoveErrors {
  const errors: BigMoveErrors = {}
  const percent = form.percent.trim()
  const max = bigMoveMaxPercent(form.direction)
  if (!WHOLE_NUMBER.test(percent) || Number(percent) < BIG_MOVE_MIN_PERCENT) {
    errors.percent = `Enter a whole number from ${BIG_MOVE_MIN_PERCENT} to ${max}.`
  } else if (Number(percent) > max) {
    errors.percent =
      form.direction === 'down'
        ? `A drop can't reach 100% — enter ${BIG_MOVE_MAX_DOWN_PERCENT} or less for drops.`
        : `Enter a whole number from ${BIG_MOVE_MIN_PERCENT} to ${max}.`
  }
  const minPrice = form.minPrice.trim().replace(/^\$/, '')
  if (!DOLLARS.test(minPrice)) {
    errors.minPrice = 'Enter a dollar amount, e.g. 1.00 (0 for no minimum).'
  } else if (Number(minPrice) > BIG_MOVE_MAX_MIN_PRICE) {
    errors.minPrice = 'Enter at most $1,000,000.'
  }
  return errors
}

/**
 * The `PUT /api/alerts/channels` body that saves the big-move settings. The PUT replaces the
 * whole row (a missing credential clears it, a missing release flag turns it off), so every
 * other field is resubmitted from the **saved** settings — never the channels card's unsaved
 * edits, which stay that card's to save. The big-move fields are a patch on the server
 * (omitted = keep), so switching off sends only the flag and keeps the saved thresholds.
 */
export function bigMoveRequest(saved: AlertChannels, form: BigMoveForm): SetAlertChannelsRequest {
  const rest: SetAlertChannelsRequest = {
    discord_webhook_url: saved.discord_webhook_url,
    discord_enabled: saved.discord_enabled,
    telegram_bot_token: saved.telegram_bot_token,
    telegram_chat_id: saved.telegram_chat_id,
    telegram_enabled: saved.telegram_enabled,
    email_enabled: saved.email_enabled,
    sld_release_enabled: saved.sld_release_enabled,
    set_release_enabled: saved.set_release_enabled,
  }
  if (!form.enabled) return { ...rest, collection_move_enabled: false }
  return {
    ...rest,
    collection_move_enabled: true,
    collection_move_percent: Number(form.percent.trim()),
    collection_move_window_days: Number(form.windowDays),
    collection_move_min_price: form.minPrice.trim().replace(/^\$/, ''),
    collection_move_direction: form.direction,
  }
}

/**
 * Whether two loads of the settings differ only in their big-move fields — i.e. the big-move
 * card saved. The channels card skips re-seeding then, so its unsaved edits survive.
 */
export function onlyBigMoveChanged(previous: AlertChannels, next: AlertChannels): boolean {
  const strip = (c: AlertChannels) =>
    JSON.stringify({
      ...c,
      collection_move_enabled: null,
      collection_move_percent: null,
      collection_move_window_days: null,
      collection_move_min_price: null,
      collection_move_direction: null,
    })
  return strip(previous) === strip(next)
}

/**
 * Whether any saved channel would deliver: a Discord webhook that is on, a Telegram bot
 * token + chat id that are on, or email when the deployment offers it and it is on. Judged on
 * the saved settings, since that is what the evaluator delivers over.
 */
export function hasDeliveryChannel(channels: AlertChannels): boolean {
  const discord = !!channels.discord_webhook_url && channels.discord_enabled
  const telegram =
    !!channels.telegram_bot_token && !!channels.telegram_chat_id && channels.telegram_enabled
  const email = channels.email_available && channels.email_enabled
  return discord || telegram || email
}
