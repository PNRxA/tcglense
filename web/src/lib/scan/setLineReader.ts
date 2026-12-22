// The tesseract worker behind the set/collector-line read. tesseract.js is a big WASM +
// trained-data payload, so it is dynamically imported the first time the camera starts
// (never at app load) and its one worker is reused; it only ever reads the small set-line
// strip. Its worker/core/traineddata are self-hosted same-origin assets (see
// tesseractAssets() in vite.config.ts), never a third-party CDN.

import { ref, type Ref } from 'vue'
// tesseract.js is a CommonJS `export =` namespace, so the type comes in via a default
// import (esModuleInterop) and the runtime via a lazy dynamic import().
import type Tesseract from 'tesseract.js'
import type { Pixels } from './stripWarp'

// Only the characters the set/collector strip can contain — constraining the OCR here
// sharply cuts misreads of that tiny text. (The foil star `★` is deliberately absent:
// tesseract's eng model has no such glyph and can never emit it — the star is found visually
// instead, see `lib/scan/foilStar`.)
const SET_WHITELIST = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789/•· '

export interface SetLineReader {
  /** True while the worker's WASM/trained-data is still downloading/initialising. */
  loading: Ref<boolean>
  /** Start loading the worker so the first real scan isn't stalled behind the download. */
  warm: () => void
  /** OCR one strip; '' when it can't be read. Never rejects. One read at a time. */
  read: (strip: Pixels) => Promise<string>
  dispose: () => void
}

export function createSetLineReader(): SetLineReader {
  const loading = ref(false)
  const canvas = typeof document !== 'undefined' ? document.createElement('canvas') : null
  let worker: Tesseract.Worker | null = null
  let workerInit: Promise<Tesseract.Worker> | null = null
  // Set once the owner is torn down, so a late async resolution disposes its resource.
  let disposed = false

  async function ensureWorker(): Promise<Tesseract.Worker> {
    if (worker) return worker
    if (!workerInit) {
      loading.value = true
      workerInit = import('tesseract.js')
        .then(({ createWorker, OEM }) =>
          // Explicit same-origin asset paths — the files the tesseractAssets() plugin in
          // vite.config.ts publishes under /tesseract/ — instead of tesseract.js's
          // cdn.jsdelivr.net defaults, so no third-party-served code ever runs with the
          // app origin's privileges (issue #451). OEM.LSTM_ONLY is the library default,
          // but it's load-bearing here: only the LSTM cores and traineddata are
          // published. workerBlobURL: false makes the worker a plain same-origin script
          // instead of a Blob wrapper, so a `worker-src 'self'` CSP (#450) can hold.
          createWorker('eng', OEM.LSTM_ONLY, {
            workerPath: `${import.meta.env.BASE_URL}tesseract/worker.min.js`,
            corePath: `${import.meta.env.BASE_URL}tesseract/core`,
            langPath: `${import.meta.env.BASE_URL}tesseract/lang`,
            workerBlobURL: false,
          }),
        )
        .then((created) => {
          // Torn down while the worker warmed up — dispose it instead of leaking a thread.
          if (disposed) {
            void created.terminate()
            throw new Error('scanner disposed')
          }
          worker = created
          return created
        })
        .catch((err) => {
          // Don't cache a failed warm-up (e.g. the model download blipped): null the promise
          // so the next capture retries rather than reusing a permanently-rejected one.
          workerInit = null
          throw err
        })
        .finally(() => {
          loading.value = false
        })
    }
    return workerInit
  }

  async function read(strip: Pixels): Promise<string> {
    try {
      const context = canvas?.getContext('2d')
      if (!canvas || !context) return ''
      const active = await ensureWorker()
      const { PSM } = await import('tesseract.js')
      await active.setParameters({
        // A block for the two-line set/collector strip (number over set code / language).
        tessedit_pageseg_mode: PSM.SINGLE_BLOCK,
        tessedit_char_whitelist: SET_WHITELIST,
      })
      canvas.width = strip.width
      canvas.height = strip.height
      context.putImageData(new ImageData(strip.data, strip.width, strip.height), 0, 0)
      const { data } = await active.recognize(canvas)
      return data.text ?? ''
    } catch {
      return ''
    }
  }

  return {
    loading,
    warm: () => void ensureWorker().catch(() => {}),
    read,
    dispose() {
      disposed = true
      const active = worker
      worker = null
      workerInit = null
      // A worker still warming up is terminated by the `disposed` check when it resolves.
      if (active) void active.terminate()
    },
  }
}
