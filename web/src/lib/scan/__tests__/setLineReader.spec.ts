import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Pixels } from '../stripWarp'

type Options = { errorHandler: (err: unknown) => void }
const mocks = vi.hoisted(() => ({
  createWorker: vi.fn<(langs: string, oem: number, options: Options) => Promise<unknown>>(),
}))
vi.mock('tesseract.js', () => ({
  createWorker: mocks.createWorker,
  OEM: { LSTM_ONLY: 1 },
  PSM: { SINGLE_BLOCK: '6' },
}))

import { createSetLineReader } from '../setLineReader'

const never = () => new Promise<never>(() => {})
const workerOf = (recognize: () => Promise<{ data: { text: string } }>) => ({
  setParameters: vi.fn<() => Promise<object>>(async () => ({})),
  recognize: vi.fn<() => Promise<{ data: { text: string } }>>(recognize),
  terminate: vi.fn<() => Promise<void>>(async () => {}),
})
const reads = (text: string) => async () => ({ data: { text } })
const strip: Pixels = { data: new Uint8ClampedArray(4), width: 1, height: 1 }

/** What a read answered within `ms`, or 'pending'. */
async function settledIn(ms: number, read: Promise<string>): Promise<string> {
  let answer = 'pending'
  void read.then((text) => (answer = text))
  await vi.advanceTimersByTimeAsync(ms)
  return answer
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal('ImageData', class {})
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({
    putImageData: () => {},
  } as unknown as CanvasRenderingContext2D)
})
afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  mocks.createWorker.mockReset()
  vi.useRealTimers()
})

describe('createSetLineReader', () => {
  it('survives a failed download, which leaves createWorker pending for good', async () => {
    mocks.createWorker.mockImplementationOnce((_langs, _oem, options) => {
      setTimeout(() => options.errorHandler('Network error'), 50)
      return never()
    })
    const reader = createSetLineReader()
    expect(await settledIn(100, reader.read(strip))).toBe('')
    expect(reader.loading.value).toBe(false)

    // Not again at once — a failed load can leave a thread behind — but soon.
    mocks.createWorker.mockResolvedValue(workerOf(reads('R 0247')))
    expect(await settledIn(100, reader.read(strip))).toBe('')
    expect(mocks.createWorker).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(10_000)
    expect(await settledIn(100, reader.read(strip))).toBe('R 0247')
  })

  it('waits for a slow load once, then does without it until it is done', async () => {
    const worker = workerOf(reads('R 0247'))
    let finish!: (created: unknown) => void
    mocks.createWorker.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)))
    const reader = createSetLineReader()
    const first = reader.read(strip)
    expect(await settledIn(9_000, first)).toBe('pending')
    expect(await settledIn(1_500, first)).toBe('')
    expect(await settledIn(10, reader.read(strip))).toBe('')
    expect(reader.loading.value).toBe(true)

    finish(worker)
    await vi.advanceTimersByTimeAsync(0)
    expect(await settledIn(10, reader.read(strip))).toBe('R 0247')
    expect(mocks.createWorker).toHaveBeenCalledTimes(1)
  })

  it('writes off a load that takes minutes, and disposes it if it still arrives', async () => {
    const worker = workerOf(reads('late'))
    let finish!: (created: unknown) => void
    mocks.createWorker.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)))
    const reader = createSetLineReader()
    reader.warm()
    await vi.advanceTimersByTimeAsync(91_000)
    expect(reader.loading.value).toBe(false)
    finish(worker)
    await vi.advanceTimersByTimeAsync(0)
    expect(worker.terminate).toHaveBeenCalledTimes(1)
  })

  it('replaces a worker that stops answering', async () => {
    const stuck = workerOf(never)
    mocks.createWorker.mockResolvedValueOnce(stuck)
    const reader = createSetLineReader()
    mocks.createWorker.mockResolvedValueOnce(workerOf(reads('R 0247')))
    expect(await settledIn(6_500, reader.read(strip))).toBe('')
    expect(stuck.terminate).toHaveBeenCalledTimes(1)
    expect(await settledIn(10, reader.read(strip))).toBe('R 0247')
  })

  it('keeps a worker whose read merely failed', async () => {
    const worker = workerOf(reads('R 0247'))
    worker.recognize.mockRejectedValueOnce('bad image')
    mocks.createWorker.mockResolvedValue(worker)
    const reader = createSetLineReader()
    expect(await settledIn(10, reader.read(strip))).toBe('')
    expect(await settledIn(10, reader.read(strip))).toBe('R 0247')
    expect(worker.terminate).not.toHaveBeenCalled()
  })

  it('disposes a worker that arrives after teardown', async () => {
    const worker = workerOf(reads(''))
    let finish!: (created: unknown) => void
    mocks.createWorker.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)))
    const reader = createSetLineReader()
    reader.warm()
    await vi.advanceTimersByTimeAsync(0)
    reader.dispose()
    finish(worker)
    await vi.advanceTimersByTimeAsync(0)
    expect(worker.terminate).toHaveBeenCalledTimes(1)
  })
})
