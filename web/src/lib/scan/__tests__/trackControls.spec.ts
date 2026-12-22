import { describe, expect, it, vi } from 'vitest'
import { createTrackControls } from '../trackControls'

function track(capabilities?: object) {
  const applyConstraints = vi.fn<(c: object) => Promise<void>>(async () => {})
  const fake = { applyConstraints, ...(capabilities && { getCapabilities: () => capabilities }) }
  return { applyConstraints, track: fake as unknown as MediaStreamTrack }
}

describe('createTrackControls', () => {
  it('asks for continuous focus and keeps asking for it alongside the torch', async () => {
    const controls = createTrackControls()
    const { applyConstraints, track: live } = track({
      torch: true,
      focusMode: ['manual', 'continuous'],
    })
    controls.attach(live)
    expect(controls.torchSupported.value).toBe(true)
    expect(applyConstraints).toHaveBeenLastCalledWith({
      advanced: [{ focusMode: 'continuous', torch: false }],
    })

    await controls.toggleTorch()
    expect(controls.torchOn.value).toBe(true)
    expect(applyConstraints).toHaveBeenLastCalledWith({
      advanced: [{ focusMode: 'continuous', torch: true }],
    })
    await controls.toggleTorch()
    expect(controls.torchOn.value).toBe(false)

    await controls.toggleTorch()
    controls.detach()
    expect(controls.torchOn.value).toBe(false)
    expect(controls.torchSupported.value).toBe(false)
  })

  it('does nothing on a track without the extensions', async () => {
    const controls = createTrackControls()
    for (const capabilities of [undefined, {}]) {
      const { applyConstraints, track: plain } = track(capabilities)
      controls.attach(plain)
      await controls.toggleTorch()
      expect(controls.torchSupported.value).toBe(false)
      expect(applyConstraints).not.toHaveBeenCalled()
    }
    controls.attach(undefined)
  })

  it('stays off when the browser refuses, and can be tried again', async () => {
    const controls = createTrackControls()
    const { applyConstraints, track: live } = track({ torch: true })
    controls.attach(live)
    applyConstraints.mockRejectedValueOnce(new Error('nope'))
    await controls.toggleTorch()
    expect(controls.torchOn.value).toBe(false)
    await controls.toggleTorch()
    expect(controls.torchOn.value).toBe(true)
  })

  it('ignores a light that comes on after the camera was switched', async () => {
    const controls = createTrackControls()
    const first = track({ torch: true })
    let finish!: () => void
    first.applyConstraints.mockReturnValueOnce(new Promise<void>((resolve) => (finish = resolve)))
    controls.attach(first.track)
    const toggling = controls.toggleTorch()
    controls.attach(track({ torch: true }).track)
    finish()
    await toggling
    expect(controls.torchOn.value).toBe(false)
  })
})
