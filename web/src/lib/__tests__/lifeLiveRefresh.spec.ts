import { describe, expect, it } from 'vitest'
import { LIVE_REFRESH_MS, liveRefreshInterval } from '@/lib/lifeLiveRefresh'

const idle = { devicesEnabled: true, active: true, pending: false, committing: false }

describe('liveRefreshInterval', () => {
  it('refreshes an idle active game when devices are enabled', () => {
    expect(liveRefreshInterval(idle)).toBe(LIVE_REFRESH_MS)
  })

  it('stays off while taps are pending or a commit is in flight', () => {
    expect(liveRefreshInterval({ ...idle, pending: true })).toBe(false)
    expect(liveRefreshInterval({ ...idle, committing: true })).toBe(false)
  })

  it('stays off without devices or on a finished game', () => {
    expect(liveRefreshInterval({ ...idle, devicesEnabled: false })).toBe(false)
    expect(liveRefreshInterval({ ...idle, active: false })).toBe(false)
  })
})
