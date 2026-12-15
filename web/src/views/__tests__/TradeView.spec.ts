import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, toValue, type MaybeRefOrGetter } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { Card, TradeLine, TradeMatches } from '@/lib/api'

// The trade page: its states, and its URL state. The authed read is mocked (capturing its key
// and `enabled` gate); the engine (`useTradeMatcher`) and the wording seam (`lib/trade.ts`)
// run for real against a memory router.
const state = vi.hoisted(() => ({
  response: null as TradeMatches | null,
  errorStatus: 0,
  pending: false,
  queryKey: [] as unknown[],
  enabled: null as MaybeRefOrGetter<boolean> | null,
  ownHandle: 'mel-0007' as string | null,
}))

vi.mock('@/lib/queries', async () => {
  const { computed } = await import('vue')
  return {
    useAuthedQuery: (opts: { queryKey: unknown[]; enabled: MaybeRefOrGetter<boolean> }) => {
      state.queryKey = opts.queryKey
      state.enabled = opts.enabled
      return {
        data: computed(() => state.response),
        error: computed(() => (state.errorStatus ? { status: state.errorStatus } : null)),
        isPending: computed(() => state.pending),
        isLoadingError: computed(() => state.errorStatus !== 0),
        isRefetchError: computed(() => false),
      }
    },
  }
})

vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({
    sessionResolved: true,
    isAuthenticated: true,
    user: { handle: state.ownHandle },
  }),
}))

vi.mock('@/composables/useCatalog', async () => {
  const { computed } = await import('vue')
  return { useGameName: () => computed(() => 'Magic') }
})

vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({ formatUsd: (raw: string | null | undefined) => (raw ? `$${raw}` : null) }),
}))

vi.mock('@/lib/seo', () => ({ usePageMeta: vi.fn<() => void>() }))

import TradeView from '../TradeView.vue'

const Passthrough = defineComponent({ template: '<div><slot /></div>' })

function card(id: string, name: string): Card {
  return { id, name, set_code: 'abc', collector_number: '1', has_image: false } as Card
}

function line(over: Partial<TradeLine> = {}): TradeLine {
  return {
    card: card('bolt', 'Lightning Bolt'),
    finish: 'regular',
    quantity: 1,
    held: 2,
    wanted: 1,
    unit_usd: '2.00',
    total_usd: '2.00',
    ...over,
  }
}

function response(over: Partial<TradeMatches> = {}): TradeMatches {
  const receive = [
    line(),
    line({ card: card('ring', 'Sol Ring'), unit_usd: null, total_usd: null }),
  ]
  const give = [
    line({
      card: card('cyc', 'Cyclonic Rift'),
      finish: 'foil',
      unit_usd: '2.25',
      total_usd: '2.25',
    }),
  ]
  return {
    handle: 'alice-0001',
    mode: 'card',
    receive: {
      available: true,
      data: receive,
      totals: {
        lines: 2,
        copies: 2,
        value_usd: '2.00',
        unpriced_lines: 1,
        unpriced_copies: 1,
        truncated: false,
      },
    },
    give: {
      available: true,
      data: give,
      totals: {
        lines: 1,
        copies: 1,
        value_usd: '2.25',
        unpriced_lines: 0,
        unpriced_copies: 0,
        truncated: false,
      },
    },
    suggestion: {
      receive: {
        data: [{ ...receive[0]!, unit_usd: '2.00', total_usd: '2.00' }],
        copies: 1,
        total_usd: '2.00',
        capped: false,
      },
      give: {
        data: [{ ...give[0]!, unit_usd: '2.25', total_usd: '2.25' }],
        copies: 1,
        total_usd: '2.25',
        capped: false,
      },
      difference_usd: '0.25',
      favours: 'them',
      balanced: true,
      tolerance_usd: '1.00',
      resolution_cents: 1,
    },
    both_ways_left_out: 0,
    ...over,
  }
}

async function mountAt(path: string, handle?: string) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: Passthrough }],
  })
  await router.push(path)
  await router.isReady()
  const wrapper = mount(TradeView, {
    props: { game: 'mtg', handle },
    global: { plugins: [router], stubs: { CardImage: true } },
  })
  await flushPromises()
  return { wrapper, router }
}

beforeEach(() => {
  state.response = response()
  state.errorStatus = 0
  state.pending = false
  state.ownHandle = 'mel-0007'
})

describe('TradeView', () => {
  it('asks for a handle and reads nothing until one is given', async () => {
    const { wrapper } = await mountAt('/wishlist/mtg/trade')
    expect(toValue(state.enabled)).toBe(false)
    expect(wrapper.text()).toContain('Enter a friend’s handle')
  })

  it('lays out the suggestion and both match lists', async () => {
    const { wrapper } = await mountAt('/wishlist/mtg/trade/alice-0001', 'alice-0001')
    expect(toValue(state.enabled)).toBe(true)
    expect(toValue(state.queryKey[2] as MaybeRefOrGetter<string>)).toBe('alice-0001')

    expect(wrapper.get('[data-testid="trade-verdict"]').text()).toBe('Balanced')
    expect(wrapper.get('[data-testid="trade-verdict-detail"]').text()).toBe(
      '$0.25 apart in alice’s favour — within $1.00.',
    )
    expect(wrapper.get('[data-testid="trade-pick-receive"]').text()).toContain('Lightning Bolt')
    expect(wrapper.get('[data-testid="trade-pick-give"]').text()).toContain('1 copy · $2.25')

    const receive = wrapper.get('[data-testid="trade-list-receive"]').text()
    expect(receive).toContain('They have what you want')
    expect(receive).toContain('2 copies · at least $2.00 · 1 copy unpriced')
    expect(receive).toContain('alice holds 2 · you want 1 of any printing')
    expect(receive).toContain('Unpriced')
    expect(receive).not.toContain('$0.00')

    const give = wrapper.get('[data-testid="trade-list-give"]')
    expect(give.text()).toContain('You hold 2 · alice wants 1 of any printing')
    expect(give.find('.bg-foil\\/15').text()).toBe('Foil')
    // A suggestion, never a promise.
    expect(wrapper.text()).toContain('not a trade binder')
    expect(wrapper.find('[data-testid="trade-both-ways"]').exists()).toBe(false)
  })

  it('notes cards left out of the suggestion because they match both ways', async () => {
    state.response = response({ both_ways_left_out: 2 })
    const { wrapper } = await mountAt('/wishlist/mtg/trade/alice-0001', 'alice-0001')
    expect(wrapper.get('[data-testid="trade-both-ways"]').text()).toContain(
      '2 cards you both want and both hold were left out',
    )
  })

  it('words an exact-printing want as that printing’s', async () => {
    state.response = response({ mode: 'printing' })
    const { wrapper } = await mountAt('/wishlist/mtg/trade/alice-0001?mode=printing', 'alice-0001')
    const receive = wrapper.get('[data-testid="trade-list-receive"]').text()
    expect(receive).toContain('alice holds 2 · you want 1')
    expect(receive).not.toContain('of any printing')
  })

  it('says when their wish list is private instead of an empty list', async () => {
    state.response = response({
      give: {
        available: false,
        data: [],
        totals: {
          lines: 0,
          copies: 0,
          value_usd: null,
          unpriced_lines: 0,
          unpriced_copies: 0,
          truncated: false,
        },
      },
      suggestion: null,
    })
    const { wrapper } = await mountAt('/wishlist/mtg/trade/alice-0001', 'alice-0001')
    expect(wrapper.find('[data-testid="trade-wishlist-private"]').exists()).toBe(true)
    expect(wrapper.get('[data-testid="trade-no-suggestion"]').text()).toContain('isn’t public')
    expect(wrapper.find('[data-testid="trade-list-give"]').text()).not.toContain('You hold nothing')
  })

  it('words a 404 as no public collection', async () => {
    state.response = null
    state.errorStatus = 404
    const { wrapper } = await mountAt('/wishlist/mtg/trade/ghost-0001', 'ghost-0001')
    expect(wrapper.get('[data-testid="trade-not-found"]').text()).toContain(
      'No public Magic collection for ghost-0001',
    )
  })

  it('answers your own handle without spending the read', async () => {
    const { wrapper } = await mountAt('/wishlist/mtg/trade/Mel-0007', 'Mel-0007')
    expect(toValue(state.enabled)).toBe(false)
    expect(wrapper.find('[data-testid="trade-self"]').exists()).toBe(true)
  })

  it('words the server’s own-handle 422 the same way', async () => {
    state.ownHandle = null
    state.response = null
    state.errorStatus = 422
    const { wrapper } = await mountAt('/wishlist/mtg/trade/mel-0007', 'mel-0007')
    expect(wrapper.find('[data-testid="trade-self"]').exists()).toBe(true)
  })

  it('puts the mode in the URL and the key', async () => {
    const { wrapper, router } = await mountAt('/wishlist/mtg/trade/alice-0001', 'alice-0001')
    const exact = wrapper.findAll('button').find((b) => b.text() === 'Exact printing')!
    await exact.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ mode: 'printing' })
    expect(toValue(state.queryKey[3] as MaybeRefOrGetter<string>)).toBe('printing')
  })

  it('checks the handle box before navigating', async () => {
    const { wrapper, router } = await mountAt('/wishlist/mtg/trade')
    const input = wrapper.get('[data-testid="trade-handle"]')
    await input.setValue('not a handle')
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(wrapper.text()).toContain('Enter a handle like alice-0001')
    expect(router.currentRoute.value.path).toBe('/wishlist/mtg/trade')

    await input.setValue('https://tcglense.com/u/alice-0001/mtg')
    await wrapper.get('form').trigger('submit')
    await flushPromises()
    expect(router.currentRoute.value.path).toBe('/wishlist/mtg/trade/alice-0001')
  })
})
