import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ref } from 'vue'
import { RouterLinkStub, mount } from '@vue/test-utils'
import type { CardDisplay } from '@/lib/api'

// One display on `/card-displays`: what it says for each state of its current card, clearing,
// and re-sending one the display couldn't show.

const mutation = () => ({
  mutate: vi.fn<(vars: unknown) => void>(),
  mutateAsync: vi.fn<(vars: unknown) => Promise<unknown>>(),
  reset: vi.fn<() => void>(),
  isPending: ref(false),
  error: ref<unknown>(null),
})
const clear = mutation()
const send = mutation()
vi.mock('@/composables/cardDisplayQueries', () => ({
  useClearDisplayCardMutation: () => clear,
  useSendDisplayCardMutation: () => send,
  useRenameCardDisplayMutation: mutation,
  useUnpairCardDisplayMutation: mutation,
}))

const { default: CardDisplayCard } = await import('@/components/cardDisplays/CardDisplayCard.vue')

const CURRENT: NonNullable<CardDisplay['current']> = {
  game: 'mtg',
  card_id: 'opt',
  face: 1,
  name: 'Opt',
  set_code: 'xln',
  collector_number: '65',
  sent_at: new Date().toISOString(),
  version: 'v2',
}

function mountCard(over: Partial<CardDisplay>) {
  const display: CardDisplay = {
    id: 4,
    name: 'Desk',
    model: 'xteink-x4',
    firmware: '0.1.0',
    created_at: '2026-12-01T00:00:00Z',
    last_seen_at: null,
    online: false,
    panel: { width: 800, height: 480, bits: 1, rotation: 90 },
    battery_percent: 61,
    current: null,
    shown: null,
    ...over,
  }
  return mount(CardDisplayCard, {
    props: { display },
    global: { stubs: { DisplayPreview: true, RouterLink: RouterLinkStub } },
  })
}
const report = (status: 'shown' | 'failed', detail: string | null = null) => ({
  version: 'v2',
  status,
  at: new Date().toISOString(),
  detail,
})
const button = (wrapper: ReturnType<typeof mountCard>, label: string) =>
  wrapper.findAll('button').find((b) => b.text() === label)

beforeEach(() => {
  clear.mutate.mockReset()
  clear.error.value = null
  send.mutate.mockReset()
})

afterEach(() => {
  vi.useRealTimers()
})

describe('CardDisplayCard', () => {
  it('keeps its times moving while the polled data stays the same', async () => {
    vi.useFakeTimers()
    const at = new Date().toISOString()
    const wrapper = mountCard({
      last_seen_at: at,
      current: { ...CURRENT, sent_at: at },
      shown: { ...report('shown'), at },
    })
    expect(wrapper.text()).toContain('Last seen just now')
    await vi.advanceTimersByTimeAsync(60 * 60 * 1000)
    expect(wrapper.text()).toContain('Last seen 1 h ago')
    expect(wrapper.text()).toMatch(/sent\s+1 h ago/)
    expect(wrapper.text()).toContain('drawn 1 h ago')
    wrapper.unmount()
  })

  it('says there is nothing to show, with nothing to clear', () => {
    const wrapper = mountCard({})
    expect(wrapper.text()).toContain('Nothing to show')
    expect(wrapper.text()).toContain('battery 61%')
    expect(wrapper.text()).toContain('480 × 800, black and white')
    expect(button(wrapper, 'Clear display')).toBeUndefined()
  })

  it('waits for a sleeping display without calling it offline', () => {
    const wrapper = mountCard({ current: CURRENT })
    expect(wrapper.text()).toContain('Waiting to wake')
    expect(wrapper.text()).toContain('appears when the display next wakes')
    expect(wrapper.text()).toContain('XLN #65')
    expect(wrapper.text()).not.toMatch(/offline/i)
    expect(button(wrapper, 'Send again')).toBeUndefined()
  })

  it('says when the card is on screen, and clears it', async () => {
    const wrapper = mountCard({ current: CURRENT, shown: report('shown') })
    expect(wrapper.text()).toContain('On screen')
    await button(wrapper, 'Clear display')!.trigger('click')
    expect(clear.mutate).toHaveBeenCalledWith(4)
  })

  it('gives the reason a card could not be shown, and sends the same face again', async () => {
    const wrapper = mountCard({ current: CURRENT, shown: report('failed', 'out of memory') })
    expect(wrapper.text()).toContain('out of memory')
    await button(wrapper, 'Send again')!.trigger('click')
    expect(send.mutate).toHaveBeenCalledWith({
      displayId: 4,
      game: 'mtg',
      cardId: 'opt',
      face: 1,
    })
  })

  it('shows a failed action', async () => {
    clear.error.value = new Error('x')
    expect(mountCard({ current: CURRENT }).find('[role="alert"]').text()).toMatch(/try again/)
  })
})
