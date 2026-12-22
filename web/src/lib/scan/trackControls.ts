// Torch and focus for the live camera track — the image-capture extensions browsers expose
// through `getCapabilities()` / `applyConstraints()`. Everything here is best-effort: most
// desktops and front cameras have neither, TypeScript's DOM lib doesn't know them, and a
// refused constraint must never disturb scanning.

import { readonly, ref, type Ref } from 'vue'

interface CaptureCapabilities {
  torch?: boolean
  focusMode?: string[]
}

export interface TrackControls {
  torchSupported: Readonly<Ref<boolean>>
  torchOn: Readonly<Ref<boolean>>
  toggleTorch: () => Promise<void>
  /** Adopt a newly live track: read its abilities and ask for continuous autofocus. */
  attach: (track: MediaStreamTrack | undefined) => void
  /** Forget the track (stopped / switched) — the light goes off with it. */
  detach: () => void
}

export function createTrackControls(): TrackControls {
  const torchSupported = ref(false)
  const torchOn = ref(false)
  let current: MediaStreamTrack | null = null
  let continuousFocus = false
  let toggling = false

  // `applyConstraints` replaces the whole set, so focus and torch always travel together —
  // sent alone, turning the light on would drop continuous focus. They also stay the only
  // constraints sent: Chrome refuses a mix of image-capture and ordinary (size) ones.
  function apply(track: MediaStreamTrack, torch: boolean): Promise<void> {
    const wanted: { torch?: boolean; focusMode?: string } = {}
    if (continuousFocus) wanted.focusMode = 'continuous'
    if (torchSupported.value) wanted.torch = torch
    return track.applyConstraints({ advanced: [wanted as MediaTrackConstraintSet] })
  }

  function detach(): void {
    current = null
    continuousFocus = false
    toggling = false
    torchSupported.value = false
    torchOn.value = false
  }

  function attach(track: MediaStreamTrack | undefined): void {
    detach()
    if (!track) return
    current = track
    let abilities: CaptureCapabilities = {}
    try {
      abilities = (track.getCapabilities?.() ?? {}) as CaptureCapabilities
    } catch {
      /* no capabilities: no torch button, default focus */
    }
    torchSupported.value = abilities.torch === true
    continuousFocus = Array.isArray(abilities.focusMode)
      ? abilities.focusMode.includes('continuous')
      : false
    if (continuousFocus) void apply(track, false).catch(() => {})
  }

  async function toggleTorch(): Promise<void> {
    const track = current
    if (!track || !torchSupported.value || toggling) return
    const next = !torchOn.value
    toggling = true
    try {
      await apply(track, next)
      // Stopped or switched while the light was changing: this track no longer counts.
      if (current === track) torchOn.value = next
    } catch {
      /* refused — the button keeps showing the light's real state */
    } finally {
      if (current === track) toggling = false
    }
  }

  return {
    torchSupported: readonly(torchSupported),
    torchOn: readonly(torchOn),
    toggleTorch,
    attach,
    detach,
  }
}
