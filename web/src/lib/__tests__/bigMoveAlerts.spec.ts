import { describe, it, expect } from 'vitest'
import type { AlertChannels } from '@/lib/api'
import {
  bigMoveFormFrom,
  bigMoveRequest,
  bigMoveSettingsKey,
  hasDeliveryChannel,
  onlyBigMoveChanged,
  validateBigMove,
  type BigMoveForm,
} from '../bigMoveAlerts'

function channels(over: Partial<AlertChannels> = {}): AlertChannels {
  return {
    discord_webhook_url: null,
    discord_enabled: true,
    telegram_bot_token: null,
    telegram_chat_id: null,
    telegram_enabled: true,
    email_enabled: false,
    email_available: false,
    sld_release_enabled: false,
    set_release_enabled: false,
    collection_move_enabled: false,
    collection_move_percent: 25,
    collection_move_window_days: 7,
    collection_move_min_price: '1.00',
    collection_move_direction: 'up',
    ...over,
  }
}

const form = (over: Partial<BigMoveForm> = {}): BigMoveForm => ({
  enabled: true,
  percent: '25',
  windowDays: '7',
  direction: 'up',
  minPrice: '1.00',
  ...over,
})

describe('bigMoveFormFrom', () => {
  it('seeds the form from the saved settings', () => {
    expect(
      bigMoveFormFrom(
        channels({
          collection_move_enabled: true,
          collection_move_percent: 40,
          collection_move_window_days: 30,
          collection_move_min_price: '2.50',
          collection_move_direction: 'both',
        }),
      ),
    ).toEqual({
      enabled: true,
      percent: '40',
      windowDays: '30',
      direction: 'both',
      minPrice: '2.50',
    })
  })

  it('reads an unknown direction as the default "up"', () => {
    expect(bigMoveFormFrom(channels({ collection_move_direction: 'sideways' })).direction).toBe(
      'up',
    )
  })
})

describe('validateBigMove', () => {
  it('accepts the server bounds inclusively', () => {
    expect(validateBigMove(form({ percent: '5' }))).toEqual({})
    expect(validateBigMove(form({ percent: '1000' }))).toEqual({})
    expect(validateBigMove(form({ minPrice: '0' }))).toEqual({})
    expect(validateBigMove(form({ minPrice: '1000000.00' }))).toEqual({})
    expect(validateBigMove(form({ minPrice: '$2.5' }))).toEqual({})
  })

  it.each(['4', '1001', '12.5', '', 'abc', '-10'])('refuses percent %j', (percent) => {
    expect(validateBigMove(form({ percent })).percent).toMatch(/5 to 1000/)
  })

  it.each(['', 'abc', '1.234', '-1'])('refuses min price %j', (minPrice) => {
    expect(validateBigMove(form({ minPrice })).minPrice).toMatch(/dollar amount/)
  })

  it('caps a drop threshold at 99%, but not a rise or either way', () => {
    expect(validateBigMove(form({ direction: 'down', percent: '99' }))).toEqual({})
    for (const percent of ['100', '1000']) {
      expect(validateBigMove(form({ direction: 'down', percent })).percent).toMatch(
        /can't reach 100%/,
      )
    }
    expect(validateBigMove(form({ direction: 'down', percent: '4' })).percent).toMatch(/5 to 99/)
    expect(validateBigMove(form({ direction: 'up', percent: '1000' }))).toEqual({})
    expect(validateBigMove(form({ direction: 'both', percent: '1000' }))).toEqual({})
  })

  it('refuses a min price over the cap', () => {
    expect(validateBigMove(form({ minPrice: '1000000.01' })).minPrice).toMatch(/1,000,000/)
  })
})

describe('bigMoveRequest', () => {
  const saved = channels({
    discord_webhook_url: 'https://discord.com/api/webhooks/1/a',
    telegram_bot_token: 't',
    telegram_chat_id: 'c',
    telegram_enabled: false,
    sld_release_enabled: true,
  })

  it('resubmits the saved channels and sends the big-move fields typed', () => {
    expect(
      bigMoveRequest(
        saved,
        form({ percent: ' 30 ', windowDays: '1', direction: 'both', minPrice: '$2.00' }),
      ),
    ).toEqual({
      discord_webhook_url: 'https://discord.com/api/webhooks/1/a',
      discord_enabled: true,
      telegram_bot_token: 't',
      telegram_chat_id: 'c',
      telegram_enabled: false,
      email_enabled: false,
      sld_release_enabled: true,
      set_release_enabled: false,
      collection_move_enabled: true,
      collection_move_percent: 30,
      collection_move_window_days: 1,
      collection_move_min_price: '2.00',
      collection_move_direction: 'both',
    })
  })

  it('switching off sends only the flag, so the saved thresholds are kept', () => {
    const body = bigMoveRequest(saved, form({ enabled: false, percent: 'junk' }))
    expect(body.collection_move_enabled).toBe(false)
    expect(body).not.toHaveProperty('collection_move_percent')
    expect(body).not.toHaveProperty('collection_move_min_price')
    expect(body.sld_release_enabled).toBe(true)
  })
})

describe('hasDeliveryChannel', () => {
  it('is false with nothing saved', () => {
    expect(hasDeliveryChannel(channels())).toBe(false)
  })

  it('needs a saved channel that is also on', () => {
    const url = 'https://discord.com/api/webhooks/1/a'
    expect(hasDeliveryChannel(channels({ discord_webhook_url: url }))).toBe(true)
    expect(hasDeliveryChannel(channels({ discord_webhook_url: url, discord_enabled: false }))).toBe(
      false,
    )
    expect(hasDeliveryChannel(channels({ telegram_bot_token: 't' }))).toBe(false)
    expect(hasDeliveryChannel(channels({ telegram_bot_token: 't', telegram_chat_id: 'c' }))).toBe(
      true,
    )
  })

  it('counts email only where the deployment offers it', () => {
    expect(hasDeliveryChannel(channels({ email_enabled: true }))).toBe(false)
    expect(hasDeliveryChannel(channels({ email_enabled: true, email_available: true }))).toBe(true)
  })
})

describe('change detection', () => {
  it('tells a big-move save from a channels save', () => {
    const a = channels()
    expect(onlyBigMoveChanged(a, channels({ collection_move_percent: 50 }))).toBe(true)
    expect(onlyBigMoveChanged(a, channels({ discord_enabled: false }))).toBe(false)
    expect(bigMoveSettingsKey(a)).toBe(bigMoveSettingsKey(channels({ email_enabled: true })))
    expect(bigMoveSettingsKey(a)).not.toBe(
      bigMoveSettingsKey(channels({ collection_move_direction: 'down' })),
    )
  })
})
