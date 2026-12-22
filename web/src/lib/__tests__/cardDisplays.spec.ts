import { describe, expect, it } from 'vitest'
import { ApiError, type CardDisplay } from '@/lib/api'
import {
  CARD_DISPLAY_CHIPS,
  cardDisplayStatus,
  displayPreviewErrorMessage,
  displaySeenLine,
  displaySendErrorMessage,
  faceLabel,
  isDisplayRefusal,
  panelLine,
} from '@/lib/cardDisplays'

const CURRENT: NonNullable<CardDisplay['current']> = {
  game: 'mtg',
  card_id: 'abc',
  face: 0,
  name: 'Opt',
  set_code: 'xln',
  collector_number: '65',
  sent_at: '2026-12-20T10:00:00Z',
  version: 'v2',
}
const report = (version: string, status: 'shown' | 'failed') => ({
  version,
  status,
  at: '2026-12-20T10:05:00Z',
  detail: null,
})

describe('cardDisplayStatus', () => {
  it('reads the current card against the last report', () => {
    expect(cardDisplayStatus({ current: null, shown: null })).toBe('empty')
    expect(cardDisplayStatus({ current: null, shown: report('v1', 'shown') })).toBe('empty')
    expect(cardDisplayStatus({ current: CURRENT, shown: null })).toBe('waiting')
    expect(cardDisplayStatus({ current: CURRENT, shown: report('v2', 'shown') })).toBe('shown')
    expect(cardDisplayStatus({ current: CURRENT, shown: report('v2', 'failed') })).toBe('failed')
  })

  it('takes a report on an older version, either way, as still waiting', () => {
    expect(cardDisplayStatus({ current: CURRENT, shown: report('v1', 'shown') })).toBe('waiting')
    expect(cardDisplayStatus({ current: CURRENT, shown: report('v1', 'failed') })).toBe('waiting')
  })
})

describe('wording', () => {
  const now = Date.parse('2026-12-20T12:00:00Z')

  it('never calls a sleeping display offline', () => {
    const lines = [
      displaySeenLine({ last_seen_at: '2026-12-20T09:00:00Z', battery_percent: 0 }, now),
      displaySeenLine({ last_seen_at: null, battery_percent: null }, now),
    ]
    expect(lines).toEqual(['Last seen 3 h ago · battery 0%', 'Hasn’t checked in yet'])
    const labels = Object.values(CARD_DISPLAY_CHIPS).map((chip) => chip.label)
    expect([...lines, ...labels].join(' ')).not.toMatch(/offline/i)
  })

  it('describes the panel as held upright', () => {
    expect(panelLine(null)).toBeNull()
    expect(panelLine({ width: 800, height: 480, bits: 1, rotation: 90 })).toBe(
      '480 × 800, black and white',
    )
    expect(panelLine({ width: 480, height: 800, bits: 2, rotation: 180 })).toBe(
      '480 × 800, 4 greys',
    )
  })

  it('labels faces', () => {
    expect(faceLabel({ name: 'Delver of Secrets' }, 0)).toBe('Front — Delver of Secrets')
    expect(faceLabel({ name: null }, 1)).toBe('Back')
  })

  it('words the refusals, and tells them from "not just now"', () => {
    const noImage = new ApiError('x', 422, 'no_image')
    const unavailable = new ApiError('x', 503)
    expect(displaySendErrorMessage(noImage)).toMatch(/no image/)
    expect(displayPreviewErrorMessage(noImage)).toMatch(/no image/)
    expect(displayPreviewErrorMessage(unavailable)).toMatch(/just now/)
    expect(displaySendErrorMessage(new ApiError('x', 404))).toMatch(/no longer paired/)
    expect(displaySendErrorMessage(new Error('x'))).toMatch(/Please try again/)
    expect(isDisplayRefusal(noImage)).toBe(true)
    expect(isDisplayRefusal(unavailable)).toBe(false)
    expect(isDisplayRefusal(null)).toBe(false)
  })
})
