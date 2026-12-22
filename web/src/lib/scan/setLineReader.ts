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

// The set line only ever helps a scan, so nothing here may hold one up for long.
/** How long a read waits for a worker that is still loading. The load itself carries on. */
const READY_WAIT_MS = 10_000
/** How long one strip may take. Ordinarily well under a second; past this the worker is stuck. */
const READ_TIMEOUT_MS = 6_000
/** How long a load may take before it is written off: megabytes over a slow connection. */
const LOAD_TIMEOUT_MS = 90_000
/** After a failed load, how long until another is tried. A failed one can leave its thread
 * behind (tesseract.js hands out nothing to terminate), so they mustn't pile up scan by scan. */
const RETRY_AFTER_MS = 10_000

/** `promise`, or a rejection once `ms` have passed. */
function within<T>(promise: Promise<T>, ms: number): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`timed out after ${ms} ms`)), ms)
    promise.then(resolve, reject).finally(() => clearTimeout(timer))
  })
}

export interface SetLineReader {
  /** True while the worker's WASM/trained-data is still downloading/initialising. */
  loading: Ref<boolean>
  /** Start loading the worker so the first real scan isn't stalled behind the download. */
  warm: () => void
  /** OCR one strip; '' when it can't be read, or not in reasonable time. Always settles, never
   * rejects. One read at a time. */
  read: (strip: Pixels) => Promise<string>
  dispose: () => void
}

export function createSetLineReader(): SetLineReader {
  const loading = ref(false)
  const canvas = typeof document !== 'undefined' ? document.createElement('canvas') : null
  let worker: Tesseract.Worker | null = null
  let workerInit: Promise<Tesseract.Worker> | null = null
  // A load some read already waited for in vain.
  let waitedFor: Promise<Tesseract.Worker> | null = null
  let retryAt = 0
  // Set once the owner is torn down, so a late async resolution disposes its resource.
  let disposed = false

  /** Load one worker. Unlike `createWorker`'s own promise this always settles: that one stays
   * pending for good when the trained data fails to download, and only `errorHandler` hears of
   * it. */
  async function loadWorker(): Promise<Tesseract.Worker> {
    const { createWorker, OEM } = await import('tesseract.js')
    let abandoned = false
    const ready = new Promise<Tesseract.Worker>((resolve, reject) => {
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
        // The packaged app ships the model unpacked (tesseractAssets() says why).
        gzip: !(import.meta.env.PROD && import.meta.env.MODE === 'app'),
        errorHandler: (err: unknown) => reject(err),
      }).then((created) => {
        // Torn down or written off while it warmed up — dispose it instead of leaking a thread.
        if (disposed || abandoned) {
          void created.terminate()
          reject(new Error('worker no longer wanted'))
        } else {
          resolve(created)
        }
      }, reject)
    })
    try {
      return await within(ready, LOAD_TIMEOUT_MS)
    } catch (err) {
      abandoned = true
      throw err
    }
  }

  function ensureWorker(): Promise<Tesseract.Worker> {
    if (workerInit) return workerInit
    if (disposed || Date.now() < retryAt) return Promise.reject(new Error('OCR unavailable'))
    loading.value = true
    const init = loadWorker()
      .then((created) => {
        worker = created
        return created
      })
      .catch((err) => {
        // Don't cache a failed warm-up (e.g. the model download blipped): null the promise
        // so a later capture retries rather than reusing a permanently-rejected one.
        workerInit = null
        retryAt = Date.now() + RETRY_AFTER_MS
        throw err
      })
      .finally(() => {
        loading.value = false
      })
    workerInit = init
    return init
  }

  /** The worker, if it is or becomes ready soon. Only the first read of a slow load waits;
   * the ones after it go without until the load is done. */
  async function readyWorker(): Promise<Tesseract.Worker> {
    if (worker) return worker
    const init = ensureWorker()
    if (waitedFor === init) throw new Error('OCR still loading')
    try {
      return await within(init, READY_WAIT_MS)
    } catch (err) {
      waitedFor = init
      throw err
    }
  }

  async function recognize(active: Tesseract.Worker, strip: Pixels): Promise<string> {
    const context = canvas?.getContext('2d')
    if (!canvas || !context) return ''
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
  }

  /** Put a new worker in the place of one that stopped answering. */
  function replaceWorker(stuck: Tesseract.Worker): void {
    void stuck.terminate()
    if (worker !== stuck) return
    worker = null
    workerInit = null
    if (disposed) return
    const init = ensureWorker()
    init.catch(() => {})
    // The scan has waited long enough: its other read doesn't wait for the replacement.
    waitedFor = init
  }

  async function read(strip: Pixels): Promise<string> {
    let active: Tesseract.Worker
    try {
      active = await readyWorker()
    } catch {
      return ''
    }
    // A read that fails outright leaves a working worker; one that never answers doesn't.
    const reading = recognize(active, strip).catch(() => '')
    try {
      return await within(reading, READ_TIMEOUT_MS)
    } catch {
      replaceWorker(active)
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
