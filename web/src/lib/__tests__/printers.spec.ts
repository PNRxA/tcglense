import { describe, expect, it } from 'vitest'
import { ApiError, isPairingCodeShaped, normalizePairingCode } from '@/lib/api'
import {
  PAIRING_CODE_NOT_FOUND,
  cancelErrorMessage,
  jobStatusChip,
  pairingErrorMessage,
  previewErrorMessage,
  printErrorMessage,
  printerModelLine,
  printerPresence,
  timeAgo,
} from '@/lib/printers'

describe('pairing codes', () => {
  it('normalises case, dashes and spaces to XXXX-XXXX', () => {
    expect(normalizePairingCode('abcd-efgh')).toBe('ABCD-EFGH')
    expect(normalizePairingCode(' ab cd ef gh ')).toBe('ABCD-EFGH')
    expect(normalizePairingCode('ABCDEFGH')).toBe('ABCD-EFGH')
    expect(normalizePairingCode('ab')).toBe('AB')
  })

  it('accepts only the unambiguous alphabet, eight characters', () => {
    expect(isPairingCodeShaped('ABCD-EFGH')).toBe(true)
    expect(isPairingCodeShaped('ABCDEFGH')).toBe(true)
    expect(isPairingCodeShaped('ABCD-EFG')).toBe(false)
    expect(isPairingCodeShaped('ABCD-EFG0')).toBe(false) // 0 is not in the alphabet
    expect(isPairingCodeShaped('ABCD-EFGI')).toBe(false) // nor I
    expect(isPairingCodeShaped('abcd-efgh')).toBe(false) // normalise first
  })
})

describe('status chips', () => {
  it('uses the status tokens, never palette classes', () => {
    expect(jobStatusChip('printed').classes).toBe('bg-success/15 text-success')
    expect(jobStatusChip('failed').classes).toBe('bg-destructive/15 text-destructive')
    expect(jobStatusChip('queued').classes).toBe('bg-info/15 text-info')
    expect(jobStatusChip('sent').classes).toBe('bg-warning/15 text-warning')
    expect(jobStatusChip('mystery')).toEqual({
      label: 'mystery',
      classes: 'bg-muted text-muted-foreground',
    })
  })
})

describe('presence', () => {
  const now = Date.parse('2026-12-18T12:00:00Z')

  it('says online, or when it was last seen', () => {
    expect(printerPresence({ online: true, last_seen_at: null }, now).label).toBe('Online')
    expect(
      printerPresence({ online: false, last_seen_at: '2026-12-18T11:55:00Z' }, now).detail,
    ).toBe('Last seen 5 min ago')
    expect(printerPresence({ online: false, last_seen_at: null }, now).detail).toBe(
      'Not connected yet',
    )
  })

  it('formats short and long gaps', () => {
    expect(timeAgo('2026-12-18T11:59:40Z', now)).toBe('just now')
    expect(timeAgo('2026-12-18T09:00:00Z', now)).toBe('3 h ago')
    expect(timeAgo(null, now)).toBeNull()
    expect(timeAgo('garbage', now)).toBeNull()
  })

  it('joins model and firmware', () => {
    expect(printerModelLine({ model: 'atom-printer', firmware: '0.1.0' })).toBe(
      'atom-printer · firmware 0.1.0',
    )
    expect(printerModelLine({ model: null, firmware: null })).toBeNull()
  })
})

describe('error messages', () => {
  it('explains an unpaired printer and a refused job', () => {
    expect(printErrorMessage(new ApiError('x', 404))).toMatch(/no longer paired/)
    expect(printErrorMessage(new ApiError('queue is full', 422))).toMatch(/queue is full/)
    expect(printErrorMessage(new Error('too long'))).toBe('too long')
  })

  it('passes a too-long card through and keeps other preview failures generic', () => {
    expect(previewErrorMessage(new ApiError('this card is too long', 422))).toBe(
      'this card is too long',
    )
    expect(previewErrorMessage(new Error('x'))).toMatch(/Could not prepare/)
  })

  it('answers every pairing 404 the same generic way', () => {
    expect(pairingErrorMessage(new ApiError('not found', 404))).toBe(PAIRING_CODE_NOT_FOUND)
  })

  it('says a claimed job is too late to cancel', () => {
    expect(cancelErrorMessage(new ApiError('conflict', 409))).toMatch(/Too late/)
  })
})
