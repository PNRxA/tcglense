import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { ref } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { onlineManager, QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { Card, PrintAssistResponse, PublicConfig } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'
import PrintAssistantButton from '../PrintAssistantButton.vue'
import PrintAssistantDialog from '../PrintAssistantDialog.vue'

// Where the assistant is offered (signed in, switched on, a printer paired — and no printer
// request otherwise), and its dialog: ask, look over, print, with the microphone only where
// the server and the browser both have one.

const api = vi.hoisted(() => ({
  getConfig: vi.fn<() => Promise<Partial<PublicConfig>>>(),
  listPrinters: vi.fn<() => Promise<unknown>>(),
  assistPrint: vi.fn<(...args: unknown[]) => Promise<PrintAssistResponse>>(),
  printCard: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
  printSlip: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
}))
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  ...api,
}))
const canRecord = vi.hoisted(() => ({ value: true }))
// Stands in for the recorder's state when a test sets it.
const recording = vi.hoisted(() => ({ state: null as { value: string } | null }))
vi.mock('@/composables/useVoiceRecorder', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/composables/useVoiceRecorder')>()),
  canRecordVoice: () => canRecord.value,
  useVoiceRecorder: () => ({
    state: (recording.state = ref('idle')),
    error: ref(null),
    start: vi.fn<() => void>(),
    stop: vi.fn<() => void>(),
    cancel: vi.fn<() => void>(),
  }),
}))

const ON = {
  printers_enabled: true,
  print_assistant_enabled: true,
  print_assistant_voice_enabled: true,
}
const DESK = { id: 1, name: 'Desk', online: true }
const ANSWER: PrintAssistResponse = {
  message: 'A Human, and a Beast of your own.',
  proposals: [
    {
      kind: 'card',
      card: {
        id: 'card-1',
        name: 'Human',
        set_name: 'Test Set',
        collector_number: '7',
        type_line: 'Token Creature — Human',
        power: '1',
        toughness: '1',
        has_image: true,
      } as Card,
      copies: 1,
    },
    {
      kind: 'slip',
      slip: { custom: { name: 'Beast', power: '4', toughness: '4', text: 'Trample' } },
      title: 'Beast',
      copies: 2,
    },
  ],
}

let wrapper: VueWrapper

async function mounted(component: object, props = {}, signedIn = true) {
  const pinia = createPinia()
  setActivePinia(pinia)
  const auth = useAuthStore()
  auth.accessToken = signedIn ? 'token' : null
  auth.sessionResolved = true
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  wrapper = mount(component, {
    props,
    attachTo: document.body,
    global: { plugins: [pinia, [VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return wrapper
}

const inBody = <T extends Element = HTMLElement>(selector: string) =>
  document.body.querySelector<T>(selector)
const button = (name: string) =>
  [...document.body.querySelectorAll('button')].find(
    (el) => (el.getAttribute('aria-label') ?? el.textContent?.trim()) === name,
  )

async function askFor(words: string) {
  const field = inBody<HTMLInputElement>('form input')!
  field.value = words
  field.dispatchEvent(new Event('input'))
  await flushPromises()
  inBody('form')!.dispatchEvent(new Event('submit', { cancelable: true }))
  await flushPromises()
}

beforeEach(() => {
  canRecord.value = true
  api.getConfig.mockReset().mockResolvedValue(ON)
  api.listPrinters.mockReset().mockResolvedValue({ printers: [DESK] })
  api.assistPrint.mockReset().mockResolvedValue(ANSWER)
  api.printCard.mockReset().mockResolvedValue({})
  api.printSlip.mockReset().mockResolvedValue({})
})

afterEach(() => {
  vi.restoreAllMocks()
  wrapper.unmount()
  document.body.innerHTML = ''
})

describe('PrintAssistantButton', () => {
  it('shows with a printer paired and the assistant on', async () => {
    expect((await mounted(PrintAssistantButton)).text()).toContain('Ask for a print')
  })

  it('hides without the assistant or without a printer', async () => {
    api.getConfig.mockResolvedValue({ ...ON, print_assistant_enabled: false })
    expect((await mounted(PrintAssistantButton)).find('button').exists()).toBe(false)
    wrapper.unmount()
    api.getConfig.mockResolvedValue(ON)
    api.listPrinters.mockResolvedValue({ printers: [] })
    expect((await mounted(PrintAssistantButton)).find('button').exists()).toBe(false)
  })

  it('asks for no printers signed out or with printers off', async () => {
    expect((await mounted(PrintAssistantButton, {}, false)).find('button').exists()).toBe(false)
    wrapper.unmount()
    api.getConfig.mockResolvedValue({ ...ON, printers_enabled: false })
    expect((await mounted(PrintAssistantButton)).find('button').exists()).toBe(false)
    expect(api.listPrinters).not.toHaveBeenCalled()
  })
})

describe('PrintAssistantDialog', () => {
  it('asks, shows what it would print, and prints only on Print', async () => {
    await mounted(PrintAssistantDialog, { open: true, lifeSessionId: 7 })
    expect(document.body.textContent).toContain('Anthropic')
    expect(button('Print')).toBeUndefined()
    await askFor('a human and a 4/4 beast')
    expect(api.assistPrint.mock.calls[0]!.slice(0, 2)).toEqual([
      'token',
      { request: 'a human and a 4/4 beast', game: 'mtg', life_session_id: 7 },
    ])
    const rows = [...document.body.querySelectorAll('li')].map((row) => row.textContent)
    expect(rows[0]).toContain('1/1 Token Creature — Human')
    expect(rows[1]).toMatch(/Beast.*4\/4.*Trample/s)
    expect(inBody('[role="status"]')!.textContent).toContain(ANSWER.message)
    // One printer: nothing to pick.
    expect(inBody('[aria-label="Printer"]')).toBeNull()
    expect(api.printCard).not.toHaveBeenCalled()

    button('Remove Human')!.click()
    await flushPromises()
    button('Print')!.click()
    await flushPromises()
    expect(api.printCard).not.toHaveBeenCalled()
    expect(api.printSlip.mock.calls).toEqual([
      ['token', 1, { ...(ANSWER.proposals[1] as { slip: object }).slip, copies: 2 }],
    ])
    expect(document.body.textContent).toContain('Sent')
  })

  it('holds Print while a request is being spoken', async () => {
    await mounted(PrintAssistantDialog, { open: true })
    await askFor('a human')
    const print = button('Print') as HTMLButtonElement
    expect(print.disabled).toBe(false)
    recording.state!.value = 'recording'
    await flushPromises()
    expect(print.disabled).toBe(true)
    recording.state!.value = 'idle'
    await flushPromises()
    expect(print.disabled).toBe(false)
  })

  // The connection goes between the check and the send: a paused print would come out later.
  it.each([
    ['card', 0, api.printCard],
    ['slip', 1, api.printSlip],
  ] as const)('never leaves a %s print waiting for the connection', async (_kind, index, send) => {
    api.assistPrint.mockResolvedValue({ ...ANSWER, proposals: [ANSWER.proposals[index]!] })
    send.mockRejectedValue(new TypeError('Failed to fetch'))
    await mounted(PrintAssistantDialog, { open: true })
    await askFor('a print')
    vi.spyOn(onlineManager, 'isOnline').mockReturnValue(false).mockReturnValueOnce(true)
    button('Print')!.click()
    await flushPromises()
    expect(send).toHaveBeenCalledTimes(1)
    expect(document.body.textContent).toContain('may already be printing')
    expect(document.body.textContent).not.toContain('Sending')
    expect((button('Print') as HTMLButtonElement).disabled).toBe(true)
  })

  it('says what else leaves the site when asked from a game', async () => {
    await mounted(PrintAssistantDialog, { open: true, lifeSessionId: 7 })
    expect(document.body.textContent).toMatch(/this game’s player names and\s+decks/)
    expect(document.body.textContent).toContain('names of tokens those decks make')
    wrapper.unmount()
    await mounted(PrintAssistantDialog, { open: true })
    expect(document.body.textContent).not.toContain('player names')
    expect(document.body.textContent).not.toContain('names of tokens')
  })

  it('offers the picker with two printers', async () => {
    api.listPrinters.mockResolvedValue({ printers: [DESK, { ...DESK, id: 2, name: 'Table' }] })
    await mounted(PrintAssistantDialog, { open: true })
    await askFor('a human')
    expect(inBody('[aria-label="Printer"]')).not.toBeNull()
  })

  it('offers the microphone only where the server and the browser have one', async () => {
    await mounted(PrintAssistantDialog, { open: true })
    expect(button('Ask by voice')).toBeDefined()
    expect(document.body.textContent).toContain('ElevenLabs')
    wrapper.unmount()

    canRecord.value = false
    await mounted(PrintAssistantDialog, { open: true })
    expect(button('Ask by voice')).toBeUndefined()
    wrapper.unmount()

    canRecord.value = true
    api.getConfig.mockResolvedValue({ ...ON, print_assistant_voice_enabled: false })
    await mounted(PrintAssistantDialog, { open: true })
    expect(button('Ask by voice')).toBeUndefined()
    expect(document.body.textContent).not.toContain('ElevenLabs')
  })
})
