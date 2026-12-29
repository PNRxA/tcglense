import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { computed, effectScope, nextTick, ref } from 'vue'
import { onlineManager } from '@tanstack/vue-query'
import { ApiError, type Card, type PrintAssistResponse, type Printer } from '@/lib/api'
import type { PrintAssistantContext } from '@/composables/usePrintAssistant'

// The dialog's engine: an answer replaces the last one, a late one is dropped, a spoken request
// is asked like a typed one, and only `print` queues — each proposal once, in order.

const printer = (id: number) => ({ id, name: `Printer ${id}`, online: true }) as Printer
const printers = ref([printer(1), printer(2)])
const calls = vi.hoisted(() => ({
  assist: vi.fn<(vars: { body: unknown; signal: AbortSignal }) => Promise<unknown>>(),
  transcribe: vi.fn<(vars: { clip: Blob; lifeSessionId?: number }) => Promise<unknown>>(),
  card: vi.fn<(vars: unknown) => Promise<unknown>>(),
  slip: vi.fn<(vars: unknown) => Promise<unknown>>(),
  remember: vi.fn<(id: number) => void>(),
  refetchPrinters: vi.fn<() => Promise<unknown>>(),
  recorder: {
    onClip: (_clip: Blob) => {},
    start: vi.fn<() => Promise<void>>(),
    stop: vi.fn<() => void>(),
    cancel: vi.fn<() => void>(),
  },
}))
const recorderState = ref('idle')
const recorderError = ref<string | null>(null)

vi.mock('@/composables/printerQueries', () => ({
  usePrinters: () => ({
    printers: computed(() => printers.value),
    query: { refetch: calls.refetchPrinters },
  }),
  useAssistPrintMutation: () => ({ mutateAsync: calls.assist }),
  useTranscribePrintRequestMutation: () => ({ mutateAsync: calls.transcribe }),
  usePrintCardMutation: () => ({ mutateAsync: calls.card }),
  usePrintSlipMutation: () => ({ mutateAsync: calls.slip }),
}))
vi.mock('@/composables/useVoiceRecorder', () => ({
  useVoiceRecorder: (onClip: (clip: Blob) => void) => {
    calls.recorder.onClip = onClip
    return { ...calls.recorder, state: recorderState, error: recorderError }
  },
}))
vi.mock('@/stores/printerPreferences', () => ({
  usePrinterPreferencesStore: () => ({ lastPrinterId: 2, remember: calls.remember }),
}))

const { usePrintAssistant } = await import('@/composables/usePrintAssistant')
const { OFFLINE_MESSAGE, UNSURE_MESSAGE } = await import('@/composables/usePrintProposals')

const ANSWER: PrintAssistResponse = {
  message: 'A Human and the Monarch.',
  proposals: [
    { kind: 'card', card: { id: 'card-1', name: 'Human' } as Card, copies: 1 },
    { kind: 'slip', slip: { helper: 'monarch' }, title: 'The Monarch', copies: 2 },
  ],
}

/** A promise the test settles. */
function held<T>() {
  let resolve!: (value: T) => void
  let reject!: (error: unknown) => void
  const promise = new Promise<T>((yes, no) => {
    resolve = yes
    reject = no
  })
  return { promise, resolve, reject }
}

function setup(context: PrintAssistantContext = { game: 'mtg' }) {
  const open = ref(true)
  const scope = effectScope()
  const assistant = scope.run(() => usePrintAssistant(open, ref(context)))!
  return { ...assistant, open, dispose: () => scope.stop() }
}

async function asked(request = 'a human and the monarch') {
  const assistant = setup()
  assistant.text.value = request
  await assistant.ask()
  return assistant
}

beforeEach(() => {
  for (const mock of [calls.assist, calls.transcribe, calls.card, calls.slip, calls.remember]) {
    mock.mockReset()
  }
  calls.refetchPrinters.mockReset().mockResolvedValue({})
  calls.recorder.start.mockReset()
  calls.recorder.stop.mockReset()
  calls.recorder.cancel.mockReset()
  calls.assist.mockResolvedValue(ANSWER)
  calls.card.mockResolvedValue({})
  calls.slip.mockResolvedValue({})
  recorderState.value = 'idle'
  recorderError.value = null
})

afterEach(() => onlineManager.setOnline(true))

describe('usePrintAssistant asking', () => {
  it('asks with the game it is about and queues nothing', async () => {
    const assistant = setup({ game: 'mtg', lifeSessionId: 7 })
    await assistant.ask()
    assistant.text.value = '   '
    await assistant.ask()
    expect(calls.assist).not.toHaveBeenCalled()

    assistant.text.value = '  the zombie my commander makes '
    await assistant.ask()
    expect(calls.assist.mock.calls[0]![0].body).toEqual({
      request: 'the zombie my commander makes',
      game: 'mtg',
      life_session_id: 7,
    })
    expect(assistant.answer.value).toBe(ANSWER.message)
    expect(assistant.list.items.value).toHaveLength(2)
    expect(calls.card).not.toHaveBeenCalled()
    expect(calls.slip).not.toHaveBeenCalled()
  })

  it('replaces the proposals when asked again, and shows none of the old ones meanwhile', async () => {
    const assistant = await asked()
    const second = held<PrintAssistResponse>()
    calls.assist.mockReturnValueOnce(second.promise)
    const asking = assistant.ask()
    expect(assistant.list.items.value).toEqual([])
    expect(assistant.list.canPrint.value).toBe(false)
    // One request at a time.
    await assistant.ask()
    expect(calls.assist).toHaveBeenCalledTimes(2)
    second.resolve({ message: 'Just the card.', proposals: [ANSWER.proposals[0]!] })
    await asking
    expect(assistant.list.items.value).toHaveLength(1)
  })

  it('drops an answer that comes after the dialog closed', async () => {
    const assistant = setup()
    const late = held<PrintAssistResponse>()
    calls.assist.mockReturnValueOnce(late.promise)
    assistant.text.value = 'a human'
    const asking = assistant.ask()
    const { signal } = calls.assist.mock.calls[0]![0]
    assistant.open.value = false
    await nextTick()
    expect(signal.aborted).toBe(true)
    late.resolve(ANSWER)
    await asking
    expect(assistant.answer.value).toBeNull()
    expect(assistant.list.items.value).toEqual([])
    // Reopened, it is blank and ready.
    assistant.open.value = true
    await nextTick()
    expect(assistant.text.value).toBe('')
    expect(assistant.phase.value).toBe('idle')
  })

  it('shows the reason it could not answer', async () => {
    calls.assist.mockRejectedValueOnce(new ApiError('you have used all 30 of today’s', 429))
    const assistant = await asked()
    expect(assistant.error.value).toBe('You have used all 30 of today’s.')
    expect(assistant.busy.value).toBe(false)
    calls.assist.mockRejectedValueOnce(new TypeError('Failed to fetch'))
    await assistant.ask()
    expect(assistant.error.value).toContain('Could not reach')
    await assistant.ask()
    expect(assistant.error.value).toBeNull()
  })
})

describe('usePrintAssistant by voice', () => {
  const clip = new Blob(['opus'], { type: 'audio/webm' })

  it('puts the words in the field and asks them, still only proposing', async () => {
    calls.transcribe.mockResolvedValueOnce({ text: 'two treasures' })
    const assistant = setup({ game: 'mtg', lifeSessionId: 7 })
    calls.recorder.onClip(clip)
    expect(assistant.phase.value).toBe('transcribing')
    await vi.waitFor(() => expect(assistant.answer.value).toBe(ANSWER.message))
    expect(calls.transcribe.mock.calls[0]![0]).toMatchObject({ clip, lifeSessionId: 7 })
    expect(assistant.text.value).toBe('two treasures')
    expect(calls.card).not.toHaveBeenCalled()
  })

  it('asks nothing when it heard nothing, or the dialog closed first', async () => {
    const assistant = setup()
    calls.transcribe.mockRejectedValueOnce(new ApiError('no words were heard', 422))
    calls.recorder.onClip(clip)
    await vi.waitFor(() => expect(assistant.error.value).toBe('No words were heard.'))

    const late = held<{ text: string }>()
    calls.transcribe.mockReturnValueOnce(late.promise)
    calls.recorder.onClip(clip)
    assistant.open.value = false
    await nextTick()
    late.resolve({ text: 'two treasures' })
    await late.promise
    await nextTick()
    expect(assistant.text.value).toBe('')
    expect(calls.assist).not.toHaveBeenCalled()
  })

  it('never sends an oversized clip', () => {
    const assistant = setup()
    calls.recorder.onClip(new Blob([new Uint8Array(512 * 1024 + 1)]))
    expect(assistant.error.value).toContain('too large')
    expect(calls.transcribe).not.toHaveBeenCalled()
  })

  it('starts, stops, and lets go of the microphone on close', async () => {
    const assistant = setup()
    assistant.toggleRecording()
    expect(calls.recorder.start).toHaveBeenCalledTimes(1)
    recorderState.value = 'recording'
    // No typed request goes out from under a recording.
    assistant.text.value = 'a human'
    await assistant.ask()
    expect(calls.assist).not.toHaveBeenCalled()
    assistant.toggleRecording()
    expect(calls.recorder.stop).toHaveBeenCalledTimes(1)
    assistant.open.value = false
    await nextTick()
    expect(calls.recorder.cancel).toHaveBeenCalled()
  })
})

describe('usePrintAssistant printing', () => {
  it('queues what is left, in order, one at a time, on the chosen printer', async () => {
    const assistant = await asked()
    const { items, print, printer: chosen } = assistant.list
    expect(chosen.value?.id).toBe(2)
    items.value[0]!.copies = 3
    const first = held<unknown>()
    calls.card.mockReturnValueOnce(first.promise)
    const printing = print()
    // A second click, and a new question, while it is being sent.
    await print()
    await assistant.ask()
    expect(calls.assist).toHaveBeenCalledTimes(1)
    expect(calls.slip).not.toHaveBeenCalled()
    first.resolve({})
    await printing
    expect(calls.card.mock.calls).toEqual([
      [{ printerId: 2, game: 'mtg', cardId: 'card-1', copies: 3 }],
    ])
    expect(calls.slip.mock.calls).toEqual([
      [{ printerId: 2, slip: { helper: 'monarch' }, copies: 2 }],
    ])
    expect(items.value.map((item) => item.status)).toEqual(['sent', 'sent'])
    expect(calls.remember).toHaveBeenCalledWith(2)

    // Everything is sent: Print has nothing left to do.
    expect(assistant.list.canPrint.value).toBe(false)
    await print()
    expect(calls.card).toHaveBeenCalledTimes(1)
  })

  it('retries only what was refused, never what was sent', async () => {
    const assistant = await asked()
    calls.card.mockRejectedValueOnce(new ApiError('its queue is full', 422))
    await assistant.list.print()
    expect(assistant.list.items.value.map((item) => item.status)).toEqual(['failed', 'sent'])
    expect(assistant.list.items.value[0]!.error).toContain('its queue is full')
    await assistant.list.print()
    expect(calls.card).toHaveBeenCalledTimes(2)
    expect(calls.slip).toHaveBeenCalledTimes(1)
  })

  it('never resends a print that got no clear answer', async () => {
    for (const lost of [new TypeError('Failed to fetch'), new ApiError('Bad gateway', 502)]) {
      calls.card.mockReset().mockRejectedValueOnce(lost)
      const assistant = await asked()
      await assistant.list.print()
      const [card] = assistant.list.items.value
      expect(card!.status).toBe('unsure')
      expect(card!.error).toContain('may already be printing')
      expect(assistant.list.canPrint.value).toBe(false)
      await assistant.list.print()
      expect(calls.card).toHaveBeenCalledTimes(1)
    }
  })

  it('skips a removed print, and stops when every other one would be refused too', async () => {
    const assistant = await asked()
    assistant.list.remove(assistant.list.items.value[0]!.key)
    await assistant.list.print()
    expect(calls.card).not.toHaveBeenCalled()
    expect(calls.slip).toHaveBeenCalledTimes(1)

    await assistant.ask()
    calls.card.mockRejectedValueOnce(new ApiError('slow down', 429))
    await assistant.list.print()
    expect(assistant.list.items.value.map((item) => item.status)).toEqual(['failed', 'ready'])
  })

  it('carries on after a close and shows how it went on reopening', async () => {
    const assistant = await asked()
    const first = held<unknown>()
    calls.card.mockReturnValueOnce(first.promise)
    const printing = assistant.list.print()
    assistant.open.value = false
    await nextTick()
    assistant.open.value = true
    await nextTick()
    expect(assistant.list.items.value).toHaveLength(2)
    first.resolve({})
    await printing
    expect(calls.slip).toHaveBeenCalledTimes(1)
  })

  it('shows once, on the next open, how a batch that ended while closed went', async () => {
    const assistant = await asked()
    const first = held<unknown>()
    calls.card.mockReturnValueOnce(first.promise)
    calls.slip.mockRejectedValueOnce(new ApiError('its queue is full', 422))
    const printing = assistant.list.print()
    const reopen = async () => {
      assistant.open.value = false
      await nextTick()
      assistant.open.value = true
      await nextTick()
    }
    assistant.open.value = false
    await nextTick()
    first.reject(new TypeError('Failed to fetch'))
    await printing

    assistant.open.value = true
    await nextTick()
    const [card, slip] = assistant.list.items.value
    expect(card).toMatchObject({ status: 'unsure', error: UNSURE_MESSAGE })
    expect(slip!.status).toBe('failed')
    expect(slip!.error).toContain('its queue is full')

    // Seen now, so the open after that is blank.
    await reopen()
    expect(assistant.list.items.value).toEqual([])
    expect(assistant.text.value).toBe('')
  })

  it('sends nothing offline, then or once back, until Print is pressed again', async () => {
    const assistant = await asked()
    onlineManager.setOnline(false)
    await assistant.list.print()
    expect(assistant.list.printing.value).toBe(false)
    expect(assistant.list.items.value.map((item) => item.status)).toEqual(['failed', 'ready'])
    expect(assistant.list.items.value[0]!.error).toBe(OFFLINE_MESSAGE)
    onlineManager.setOnline(true)
    await nextTick()
    expect(calls.card).not.toHaveBeenCalled()
    expect(calls.slip).not.toHaveBeenCalled()

    await assistant.list.print()
    expect(calls.card).toHaveBeenCalledTimes(1)
    expect(calls.slip).toHaveBeenCalledTimes(1)
  })

  it('stops when the connection drops mid-send, never resending the one it lost', async () => {
    const assistant = await asked()
    calls.card.mockImplementationOnce(async () => {
      onlineManager.setOnline(false)
      throw new TypeError('Failed to fetch')
    })
    await assistant.list.print()
    expect(assistant.list.items.value.map((item) => item.status)).toEqual(['unsure', 'failed'])
    expect(assistant.list.items.value[1]!.error).toBe(OFFLINE_MESSAGE)
    expect(calls.slip).not.toHaveBeenCalled()

    onlineManager.setOnline(true)
    await assistant.list.print()
    expect(calls.card).toHaveBeenCalledTimes(1)
    expect(calls.slip).toHaveBeenCalledTimes(1)
  })

  it('says how many copies went out when the field was emptied', async () => {
    const assistant = await asked()
    const [card] = assistant.list.items.value
    // What the number field reports for an empty one.
    card!.copies = undefined as unknown as number
    await assistant.list.print()
    expect(calls.card.mock.calls[0]![0]).toMatchObject({ copies: 1 })
    expect(card!.copies).toBe(1)
  })

  it('asks which printers are online on every open', async () => {
    const assistant = setup()
    assistant.open.value = false
    await nextTick()
    expect(calls.refetchPrinters).not.toHaveBeenCalled()
    assistant.open.value = true
    await nextTick()
    expect(calls.refetchPrinters).toHaveBeenCalledTimes(1)
  })
})
