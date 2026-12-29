import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope } from 'vue'
import { canRecordVoice, MAX_RECORDING_MS, useVoiceRecorder } from '@/composables/useVoiceRecorder'

// The recorder's lifecycle: the microphone is asked for only by `start`, held only while
// recording, and released however it ends; a cancelled recording never hands over a clip.

class FakeRecorder {
  static supported = ['audio/webm;codecs=opus']
  static last: FakeRecorder
  static isTypeSupported(type: string) {
    return FakeRecorder.supported.includes(type)
  }
  state = 'inactive'
  mimeType: string
  data = new Blob(['opus'])
  ondataavailable: ((event: { data: Blob }) => void) | null = null
  onstop: (() => void) | null = null
  onerror: ((event: unknown) => void) | null = null
  constructor(_stream: unknown, options: { mimeType?: string }) {
    this.mimeType = options.mimeType ?? ''
    FakeRecorder.last = this
  }
  start() {
    this.state = 'recording'
  }
  /** Like a browser's: the last bytes and `stop` arrive in later tasks. */
  stop() {
    this.state = 'inactive'
    setTimeout(() => {
      this.ondataavailable?.({ data: this.data })
      this.onstop?.()
    })
  }
}

const track = { stop: vi.fn<() => void>() }
const stream = { getTracks: () => [track] }
const getUserMedia = vi.fn<() => Promise<unknown>>()
const onClip = vi.fn<(clip: Blob) => void>()

function setup() {
  const scope = effectScope()
  const recorder = scope.run(() => useVoiceRecorder(onClip))!
  return { ...recorder, dispose: () => scope.stop() }
}

beforeEach(() => {
  vi.useFakeTimers()
  FakeRecorder.supported = ['audio/webm;codecs=opus']
  track.stop.mockReset()
  onClip.mockReset()
  getUserMedia.mockReset().mockResolvedValue(stream)
  vi.stubGlobal('MediaRecorder', FakeRecorder)
  vi.stubGlobal('navigator', { mediaDevices: { getUserMedia } })
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('canRecordVoice', () => {
  it('needs a microphone API and a type the server takes', () => {
    expect(canRecordVoice()).toBe(true)
    FakeRecorder.supported = ['audio/mp4']
    expect(canRecordVoice()).toBe(true)
    FakeRecorder.supported = ['audio/x-other']
    expect(canRecordVoice()).toBe(false)
    FakeRecorder.supported = ['audio/mp4']
    vi.stubGlobal('navigator', {})
    expect(canRecordVoice()).toBe(false)
    vi.stubGlobal('navigator', { mediaDevices: { getUserMedia } })
    vi.stubGlobal('MediaRecorder', undefined)
    expect(canRecordVoice()).toBe(false)
    expect(getUserMedia).not.toHaveBeenCalled()
  })
})

describe('useVoiceRecorder', () => {
  it('records from start to stop and releases the microphone', async () => {
    const recorder = setup()
    expect(getUserMedia).not.toHaveBeenCalled()
    await recorder.start()
    expect(recorder.state.value).toBe('recording')
    vi.advanceTimersByTime(2_000)
    recorder.stop()
    expect(recorder.state.value).toBe('stopping')
    expect(track.stop).toHaveBeenCalled()
    vi.advanceTimersByTime(1)
    expect(recorder.state.value).toBe('idle')
    expect(onClip).toHaveBeenCalledTimes(1)
    expect(onClip.mock.calls[0]![0].type).toBe('audio/webm;codecs=opus')
    // The auto-stop belonged to that recording.
    vi.advanceTimersByTime(MAX_RECORDING_MS * 2)
    expect(onClip).toHaveBeenCalledTimes(1)
  })

  it('stops itself at the limit', async () => {
    const recorder = setup()
    await recorder.start()
    vi.advanceTimersByTime(MAX_RECORDING_MS - 1)
    expect(recorder.state.value).toBe('recording')
    vi.advanceTimersByTime(2)
    expect(onClip).toHaveBeenCalledTimes(1)
    expect(track.stop).toHaveBeenCalled()
  })

  it('ends when the microphone goes away by itself', async () => {
    const recorder = setup()
    await recorder.start()
    vi.advanceTimersByTime(1_000)
    FakeRecorder.last.stop()
    vi.advanceTimersByTime(1)
    expect(recorder.state.value).toBe('idle')
    expect(onClip).toHaveBeenCalledTimes(1)
  })

  it('starts one recording however often it is tapped', async () => {
    const recorder = setup()
    await Promise.all([recorder.start(), recorder.start()])
    await recorder.start()
    expect(getUserMedia).toHaveBeenCalledTimes(1)
  })

  it('says why when there is no microphone to use', async () => {
    const recorder = setup()
    for (const [name, words] of [
      ['NotAllowedError', 'blocked'],
      ['NotFoundError', 'No microphone'],
      ['NotReadableError', 'in use'],
      ['Other', 'Could not record'],
    ] as const) {
      getUserMedia.mockRejectedValueOnce(new DOMException('x', name))
      await recorder.start()
      expect(recorder.state.value).toBe('idle')
      expect(recorder.error.value).toContain(words)
    }
    // Trying again clears the message.
    await recorder.start()
    expect(recorder.error.value).toBeNull()
  })

  it('refuses an empty recording and a double tap', async () => {
    const recorder = setup()
    await recorder.start()
    vi.advanceTimersByTime(50)
    recorder.stop()
    vi.advanceTimersByTime(1)
    expect(recorder.error.value).toContain('Nothing was recorded')

    await recorder.start()
    FakeRecorder.last.data = new Blob([])
    vi.advanceTimersByTime(2_000)
    recorder.stop()
    vi.advanceTimersByTime(1)
    expect(recorder.error.value).toContain('Nothing was recorded')
    expect(onClip).not.toHaveBeenCalled()
  })

  it('drops the clip and the microphone when cancelled or unmounted', async () => {
    const recorder = setup()
    await recorder.start()
    vi.advanceTimersByTime(2_000)
    recorder.cancel()
    expect(track.stop).toHaveBeenCalledTimes(1)
    expect(FakeRecorder.last.state).toBe('inactive')

    // Cancelled between the stop and the last bytes.
    await recorder.start()
    vi.advanceTimersByTime(2_000)
    recorder.stop()
    recorder.dispose()
    vi.advanceTimersByTime(MAX_RECORDING_MS * 2)
    expect(recorder.state.value).toBe('idle')
    expect(onClip).not.toHaveBeenCalled()
  })

  it('lets go of a microphone granted after it was cancelled', async () => {
    let grant!: (value: unknown) => void
    getUserMedia.mockReturnValueOnce(new Promise((resolve) => (grant = resolve)))
    const recorder = setup()
    const starting = recorder.start()
    expect(recorder.state.value).toBe('starting')
    recorder.stop()
    expect(recorder.state.value).toBe('idle')
    grant(stream)
    await starting
    expect(track.stop).toHaveBeenCalledTimes(1)
    expect(recorder.state.value).toBe('idle')
  })

  it('releases everything when the recorder breaks', async () => {
    const recorder = setup()
    await recorder.start()
    FakeRecorder.last.onerror?.({ error: new Error('encoder') })
    expect(recorder.error.value).toContain('Could not record')
    expect(track.stop).toHaveBeenCalled()
    expect(recorder.state.value).toBe('idle')
  })
})
