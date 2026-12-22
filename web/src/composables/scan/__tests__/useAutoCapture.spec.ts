import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest'
import { effectScope, ref, type EffectScope } from 'vue'
import { flushPromises } from '@vue/test-utils'
import { useAutoCapture, type CaptureResult } from '../useAutoCapture'

function state() {
  return {
    enabled: ref(true),
    ready: ref(false),
    captureEnabled: ref(true),
    blocked: ref(false),
    hasMatch: ref(false),
    cardDetected: ref(true),
  }
}

let scope: EffectScope
let auto: ReturnType<typeof useAutoCapture>
let s: ReturnType<typeof state>
let capture: Mock<() => Promise<CaptureResult>>

beforeEach(() => {
  s = state()
  capture = vi.fn<() => Promise<CaptureResult>>().mockResolvedValue('matched')
  scope = effectScope()
  auto = scope.run(() => useAutoCapture({ ...s, capture }))!
})
afterEach(() => scope.stop())

async function set(field: keyof typeof s, value: boolean) {
  s[field].value = value
  await flushPromises()
}

describe('useAutoCapture', () => {
  it('captures once per steady card', async () => {
    await set('ready', true)
    expect(capture).toHaveBeenCalledTimes(1)
    await set('captureEnabled', false)
    await set('captureEnabled', true)
    expect(capture).toHaveBeenCalledTimes(1)
    await set('ready', false)
    await set('ready', true)
    expect(capture).toHaveBeenCalledTimes(2)
  })

  it.each<CaptureResult>([null, 'unmatched'])(
    'does not loop on a card that came to nothing (%s)',
    async (result) => {
      capture.mockResolvedValue(result)
      await set('ready', true)
      await set('cardDetected', false)
      await set('cardDetected', true)
      expect(capture).toHaveBeenCalledTimes(1)
    },
  )

  it('stays idle while off or blocked, and catches up afterwards', async () => {
    await set('enabled', false)
    await set('blocked', true)
    await set('ready', true)
    await set('enabled', true)
    expect(capture).not.toHaveBeenCalled()
    await set('blocked', false)
    expect(capture).toHaveBeenCalledTimes(1)
  })

  it('never overlaps two captures, and takes a card that settled meanwhile', async () => {
    let finish!: (value: CaptureResult) => void
    capture.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)))
    await set('ready', true)
    await set('ready', false)
    await set('ready', true)
    expect(capture).toHaveBeenCalledTimes(1)
    finish('matched')
    await flushPromises()
    expect(capture).toHaveBeenCalledTimes(2)
  })

  it('takes the refused card again once the user has cleared the one before it', async () => {
    await set('hasMatch', true)
    capture.mockImplementationOnce(async () => {
      s.ready.value = false
      s.blocked.value = true
      return 'busy'
    })
    await set('ready', true)
    // "Not now" drops the question but keeps the old card: asking again at once would loop.
    await set('blocked', false)
    expect(capture).toHaveBeenCalledTimes(1)
    await set('hasMatch', false)
    expect(capture).toHaveBeenCalledTimes(2)
  })

  it('never runs again by itself for a refusal with no card on screen', async () => {
    capture.mockResolvedValue('busy')
    await set('ready', true)
    expect(capture).toHaveBeenCalledTimes(1)
  })

  it('forgets a refused card that left the view', async () => {
    await set('hasMatch', true)
    capture.mockResolvedValueOnce('busy')
    await set('ready', true)
    await set('cardDetected', false)
    await set('cardDetected', true)
    await set('hasMatch', false)
    expect(capture).toHaveBeenCalledTimes(1)
  })

  describe('after a doubtful read held behind the card on screen', () => {
    beforeEach(async () => {
      await set('hasMatch', true)
      capture.mockImplementationOnce(async () => {
        s.ready.value = false
        s.blocked.value = true
        return 'unsure'
      })
      await set('ready', true)
    })

    it('takes it again once that card is finished', async () => {
      s.hasMatch.value = false
      await set('blocked', false)
      expect(capture).toHaveBeenCalledTimes(2)
    })

    it('drops it when the user dealt with it there', async () => {
      await set('blocked', false)
      await set('hasMatch', false)
      expect(capture).toHaveBeenCalledTimes(1)
    })

    it('drops it when the user scanned by hand', async () => {
      auto.forget()
      s.hasMatch.value = false
      await set('blocked', false)
      expect(capture).toHaveBeenCalledTimes(1)
    })
  })
})
