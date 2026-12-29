import { onScopeDispose, readonly, ref } from 'vue'

// One short microphone clip: tap to start, tap to stop, and it stops itself. The browser asks
// for the microphone only from `start()` (a click), and the microphone is released the moment a
// recording ends for any reason — stopped, cancelled, failed, or its component gone. A clip
// from a run that was cancelled is dropped, even one whose permission prompt is answered late.

/** Longest clip: a request is a sentence, and the server caps the bytes. */
export const MAX_RECORDING_MS = 10_000
/** Shorter than this is a double tap, not a request. */
const MIN_RECORDING_MS = 300
/** Speech needs no more, and it keeps ten seconds far under the server's cap. */
const AUDIO_BITS_PER_SECOND = 32_000

/** What we can record, best first; every one is a type the server takes. */
const RECORDING_TYPES = [
  'audio/webm;codecs=opus',
  'audio/webm',
  'audio/mp4', // Safari
  'audio/ogg;codecs=opus',
]

/** The type this browser records in, or null when it can't record one we can send. */
function recordingType(): string | null {
  if (typeof MediaRecorder === 'undefined') return null
  return RECORDING_TYPES.find((type) => MediaRecorder.isTypeSupported(type)) ?? null
}

/** Whether a microphone clip is possible here at all (a page not on HTTPS has no
 *  `mediaDevices`). It says nothing about permission, which only `start` asks for. */
export function canRecordVoice(): boolean {
  return (
    typeof navigator !== 'undefined' &&
    typeof navigator.mediaDevices?.getUserMedia === 'function' &&
    recordingType() !== null
  )
}

function microphoneErrorMessage(error: unknown): string {
  const name = error instanceof Error || error instanceof DOMException ? error.name : ''
  if (name === 'NotAllowedError' || name === 'SecurityError') {
    return 'The microphone is blocked for this site. Allow it in your browser, or type instead.'
  }
  if (name === 'NotFoundError' || name === 'OverconstrainedError') {
    return 'No microphone was found. Connect one, or type instead.'
  }
  if (name === 'NotReadableError' || name === 'AbortError') {
    return 'The microphone is in use by something else. Close it there, or type instead.'
  }
  return 'Could not record from the microphone. Type instead.'
}

const NOTHING_RECORDED = 'Nothing was recorded. Tap the microphone, speak, then tap it again.'

/** `starting`: waiting for permission. `stopping`: waiting for the last bytes. */
export type RecorderState = 'idle' | 'starting' | 'recording' | 'stopping'

export function useVoiceRecorder(onClip: (clip: Blob) => void) {
  const state = ref<RecorderState>('idle')
  const error = ref<string | null>(null)

  /** Bumped by every start and cancel: whatever belongs to an older run is dropped. */
  let run = 0
  let stream: MediaStream | null = null
  let recorder: MediaRecorder | null = null
  let timer: ReturnType<typeof setTimeout> | undefined

  function release() {
    clearTimeout(timer)
    stream?.getTracks().forEach((track) => track.stop())
    stream = null
    recorder = null
  }

  function fail(message: string) {
    run += 1
    release()
    state.value = 'idle'
    error.value = message
  }

  async function start() {
    if (state.value !== 'idle') return
    const mine = ++run
    state.value = 'starting'
    error.value = null
    try {
      const granted = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1 } })
      if (mine !== run) {
        granted.getTracks().forEach((track) => track.stop())
        return
      }
      stream = granted
      record(mine, granted)
    } catch (err) {
      if (mine === run) fail(microphoneErrorMessage(err))
    }
  }

  function record(mine: number, source: MediaStream) {
    const mimeType = recordingType() ?? undefined
    const active = new MediaRecorder(source, {
      mimeType,
      audioBitsPerSecond: AUDIO_BITS_PER_SECOND,
    })
    const chunks: Blob[] = []
    const startedAt = Date.now()
    active.ondataavailable = (event) => {
      if (event.data.size > 0) chunks.push(event.data)
    }
    active.onerror = (event) => {
      if (mine === run) fail(microphoneErrorMessage((event as ErrorEvent).error))
    }
    // Also fires when the microphone goes away by itself (unplugged, revoked).
    active.onstop = () => {
      if (mine !== run) return
      const clip = new Blob(chunks, { type: active.mimeType || mimeType })
      if (clip.size === 0 || Date.now() - startedAt < MIN_RECORDING_MS) {
        fail(NOTHING_RECORDED)
        return
      }
      release()
      state.value = 'idle'
      onClip(clip)
    }
    recorder = active
    active.start()
    state.value = 'recording'
    timer = setTimeout(stop, MAX_RECORDING_MS)
  }

  /** End the recording and hand over the clip. */
  function stop() {
    if (state.value === 'starting') return cancel()
    if (state.value !== 'recording' || !recorder) return
    state.value = 'stopping'
    clearTimeout(timer)
    recorder.stop()
    // The recorder already has what it heard; let go of the microphone now.
    stream?.getTracks().forEach((track) => track.stop())
  }

  /** Forget the recording: no clip, microphone released, the last message cleared. */
  function cancel() {
    run += 1
    const active = recorder
    release()
    if (active && active.state !== 'inactive') active.stop()
    state.value = 'idle'
    error.value = null
  }

  onScopeDispose(cancel)

  return { state: readonly(state), error: readonly(error), start, stop, cancel }
}
