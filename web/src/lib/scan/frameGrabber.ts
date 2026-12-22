// One video instant, at the two resolutions a capture needs: a bounded frame for detection
// and the fingerprint crop, and the camera's own pixels for the tiny print. Both come from
// a single draw of the <video> — the bounded frame is downscaled from the native one — so
// the quad found on the small frame is exactly where the card is on the large one.

import type { PixelSource } from './stripWarp'

/** Cap on the bounded frame's long edge — keeps the per-frame CV cheap on a mid phone
 * without hurting corner accuracy. */
const FRAME_MAX = 1000

/** Cap on the native frame's long edge. 1080p (what is asked for) passes untouched; a
 * camera that insists on 4K would cost ~33 MB per frame for detail the strips can't use. */
const NATIVE_MAX = 2560

export interface FrameGrabber {
  /** The current frame, bounded. */
  grab: (video: HTMLVideoElement) => ImageData | null
  /** The current frame both ways. `native` reads from a reused canvas: use it before the
   * next grab, without awaiting in between. */
  grabWithNative: (video: HTMLVideoElement) => { frame: ImageData; native: PixelSource } | null
  /** Give the large backing store back (phones cap total canvas memory). */
  release: () => void
}

function fit(width: number, height: number, max: number): { width: number; height: number } {
  const scale = Math.min(1, max / Math.max(width, height))
  return {
    width: Math.max(1, Math.round(width * scale)),
    height: Math.max(1, Math.round(height * scale)),
  }
}

export function createFrameGrabber(): FrameGrabber {
  const makeCanvas = () =>
    typeof document !== 'undefined' ? document.createElement('canvas') : null
  const boundedCanvas = makeCanvas()
  const nativeCanvas = makeCanvas()

  function draw(
    canvas: HTMLCanvasElement | null,
    source: CanvasImageSource,
    size: { width: number; height: number },
  ): CanvasRenderingContext2D | null {
    if (!canvas) return null
    canvas.width = size.width
    canvas.height = size.height
    const context = canvas.getContext('2d', { willReadFrequently: true })
    context?.drawImage(source, 0, 0, size.width, size.height)
    return context
  }

  function bounded(video: HTMLVideoElement, source: CanvasImageSource): ImageData | null {
    const size = fit(video.videoWidth, video.videoHeight, FRAME_MAX)
    const context = draw(boundedCanvas, source, size)
    return context?.getImageData(0, 0, size.width, size.height) ?? null
  }

  function grab(video: HTMLVideoElement): ImageData | null {
    if (!video.videoWidth || !video.videoHeight) return null
    return bounded(video, video)
  }

  return {
    grab,
    grabWithNative(video) {
      if (!video.videoWidth || !video.videoHeight) return null
      const size = fit(video.videoWidth, video.videoHeight, NATIVE_MAX)
      if (Math.max(size.width, size.height) > FRAME_MAX) {
        const context = draw(nativeCanvas, video, size)
        const frame = context && nativeCanvas ? bounded(video, nativeCanvas) : null
        if (context && frame) {
          const read = (x: number, y: number, width: number, height: number) =>
            context.getImageData(x, y, width, height).data
          return { frame, native: { ...size, read } }
        }
      }
      // A small camera (or no large canvas to be had): the bounded frame is the best there is.
      const frame = grab(video)
      const context = boundedCanvas?.getContext('2d', { willReadFrequently: true })
      if (!frame || !context) return null
      const read = (x: number, y: number, width: number, height: number) =>
        context.getImageData(x, y, width, height).data
      return { frame, native: { width: frame.width, height: frame.height, read } }
    },
    release() {
      if (nativeCanvas) nativeCanvas.width = nativeCanvas.height = 0
    },
  }
}
