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
    capturedInView: ref(false),
    owed: ref(false),
  }
}

let scope: EffectScope
let auto: ReturnType<typeof useAutoCapture>
let s: ReturnType<typeof state>
let capture: Mock<() => Promise<CaptureResult>>
let release: Mock<() => void>

beforeEach(() => {
  s = state()
  capture = vi.fn<() => Promise<CaptureResult>>().mockResolvedValue('matched')
  // Like the camera: a released card is one it hasn't captured, offered once held still again.
  release = vi.fn<() => void>(() => {
    s.capturedInView.value = false
  })
  scope = effectScope()
  auto = scope.run(() => useAutoCapture({ ...s, capture, release }))!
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
      await set('captureEnabled', false)
      await set('captureEnabled', true)
      expect(capture).toHaveBeenCalledTimes(1)
      expect(release).not.toHaveBeenCalled()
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

  /** One capture of a card in view that comes to `result`, with the camera counting it. */
  async function captureOf(result: CaptureResult, owed = true) {
    capture.mockImplementationOnce(async () => {
      s.ready.value = false
      s.capturedInView.value = true
      s.owed.value = owed
      return result
    })
    await set('ready', true)
  }

  describe.each<CaptureResult>(['refused', 'unsure'])('a card in view that was %s', (result) => {
    beforeEach(async () => {
      await set('hasMatch', true)
      await captureOf(result)
    })

    it('is given back once the card on screen is finished, and only once', async () => {
      expect(auto.held.value).toBe(true)
      expect(release).not.toHaveBeenCalled()
      await set('hasMatch', false)
      expect(release).toHaveBeenCalledTimes(1)
      expect(auto.held.value).toBe(false)
      await set('hasMatch', true)
      await set('hasMatch', false)
      expect(release).toHaveBeenCalledTimes(1)
    })

    it('waits through a problem that clears while that card stays on screen', async () => {
      await set('blocked', true)
      await set('blocked', false)
      expect(auto.held.value).toBe(true)
      expect(release).not.toHaveBeenCalled()
    })

    it('waits through a tap the camera or the server could not answer', async () => {
      auto.record(null)
      auto.record('unmatched')
      await set('hasMatch', false)
      expect(release).toHaveBeenCalledTimes(1)
    })

    it('is dropped when it leaves, for the next card too', async () => {
      await set('capturedInView', false)
      await set('capturedInView', true)
      expect(auto.held.value).toBe(false)
      await set('hasMatch', false)
      expect(release).not.toHaveBeenCalled()
    })

    it('is dropped when the user counted it, or a tap took it in', async () => {
      await set('owed', false)
      expect(auto.held.value).toBe(false)
      await set('owed', true)
      auto.record('copy')
      await set('hasMatch', false)
      expect(release).not.toHaveBeenCalled()
    })
  })

  it('does not make the next card wait for one that had already left', async () => {
    await set('hasMatch', true)
    s.owed.value = true
    auto.record('unsure')
    await set('hasMatch', false)
    await set('capturedInView', true)
    expect(release).not.toHaveBeenCalled()
  })

  it('gives a card back at once when the panel was only busy', async () => {
    await set('hasMatch', true)
    await captureOf('busy')
    expect(release).toHaveBeenCalledTimes(1)
  })

  it('never gives back a card that was already counted', async () => {
    await set('hasMatch', true)
    await captureOf('busy', false)
    await set('ready', false)
    await captureOf('refused', false)
    await set('hasMatch', false)
    expect(release).not.toHaveBeenCalled()
  })
})
