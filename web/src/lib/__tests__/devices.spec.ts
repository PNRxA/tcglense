import { describe, expect, it } from 'vitest'
import { deviceModelLine, devicePresence, timeAgo } from '@/lib/devices'

describe('presence', () => {
  const now = Date.parse('2026-12-18T12:00:00Z')

  it('says online, or when it was last seen', () => {
    expect(devicePresence({ online: true, last_seen_at: null }, now).label).toBe('Online')
    expect(
      devicePresence({ online: false, last_seen_at: '2026-12-18T11:55:00Z' }, now).detail,
    ).toBe('Last seen 5 min ago')
    expect(devicePresence({ online: false, last_seen_at: null }, now).detail).toBe(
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
    expect(deviceModelLine({ model: 'atom-printer', firmware: '0.1.0' })).toBe(
      'atom-printer · firmware 0.1.0',
    )
    expect(deviceModelLine({ model: null, firmware: null })).toBeNull()
  })
})
