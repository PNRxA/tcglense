import { describe, expect, it, vi } from 'vitest'
import { ref } from 'vue'
import { mount } from '@vue/test-utils'
import type {
  Card,
  CollectionMover,
  CollectionMoverList,
  CollectionMovers as CollectionMoversResponse,
  CollectionSealedMover,
  CollectionSealedMoverList,
  Product,
} from '@/lib/api'
import CollectionMovers from '../CollectionMovers.vue'

const h = vi.hoisted(() => ({
  query: {} as Record<string, unknown>,
  opts: undefined as { enabled?: { value: boolean } } | undefined,
  minPrice: undefined as { value: number } | undefined,
}))
vi.mock('@/composables/useCollection', () => ({
  useCollectionMoversQuery: (
    _game: unknown,
    _window: unknown,
    minPrice: typeof h.minPrice,
    opts?: typeof h.opts,
  ) => {
    h.minPrice = minPrice
    h.opts = opts
    return h.query
  },
}))

vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({ formatUsd: (amount: string) => `$${amount}` }),
}))

const cardMover: CollectionMover = {
  card: { id: 'card-1', name: 'Singles winner' } as Card,
  quantity: 1,
  foil_quantity: 0,
  foil: false,
  price_now: '12.00',
  price_prev: '10.00',
  change_usd: '2.00',
  change_pct: 20,
}
const sealedMover: CollectionSealedMover = {
  product: { id: 'product-1', name: 'Sealed winner' } as Product,
  quantity: 1,
  foil_quantity: 0,
  foil: false,
  price_now: '60.00',
  price_prev: '50.00',
  change_usd: '10.00',
  change_pct: 20,
}

const pctCardMover: CollectionMover = {
  ...cardMover,
  card: { id: 'card-2', name: 'Percent winner' } as Card,
  price_now: '3.00',
  price_prev: '1.50',
  change_usd: '1.50',
  change_pct: 100,
}

const pctSealedMover: CollectionSealedMover = {
  ...sealedMover,
  product: { id: 'product-2', name: 'Sealed percent winner' } as Product,
  price_now: '8.00',
  price_prev: '4.00',
  change_usd: '4.00',
  change_pct: 100,
}

function cardList(): CollectionMoverList {
  return { gainers: [cardMover], losers: [], pct_gainers: [pctCardMover], pct_losers: [] }
}
function sealedList(): CollectionSealedMoverList {
  return { gainers: [sealedMover], losers: [], pct_gainers: [pctSealedMover], pct_losers: [] }
}

const movers: CollectionMoversResponse = {
  as_of: '2026-07-10',
  day_as_of: '2026-07-09',
  min_price_usd: '1.00',
  day: cardList(),
  week: cardList(),
  month: cardList(),
  year: cardList(),
  two_year: cardList(),
  three_year: cardList(),
  all_time: cardList(),
  sealed: {
    as_of: '2026-07-11',
    day_as_of: '2026-07-08',
    day: sealedList(),
    week: sealedList(),
    month: sealedList(),
    year: sealedList(),
    two_year: sealedList(),
    three_year: sealedList(),
    all_time: sealedList(),
  },
}

// Mirrors the component's Intl formatting so the expected labels track the host locale
// (a hard-coded 'Jul 10' only passes on machines that resolve to a US-style locale).
function asOfLabel(iso: string) {
  return new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' }).format(
    new Date(`${iso}T00:00:00`),
  )
}

const stubs = {
  MoverRow: {
    props: ['mover'],
    template:
      '<div class="mover-stub">{{ mover.card ? mover.card.name : mover.product.name }}</div>',
  },
}

const button = (wrapper: ReturnType<typeof mount>, text: string) =>
  wrapper.findAll('button').find((b) => b.text() === text)

async function mountOpen() {
  const wrapper = mount(CollectionMovers, { props: { game: 'mtg' }, global: { stubs } })
  await wrapper.find('button[aria-expanded]').trigger('click')
  return wrapper
}

describe('CollectionMovers', () => {
  it('switches to the % ranking, whose floor is a server param shown only in % mode', async () => {
    h.query = { data: ref(movers), isPending: ref(false), isError: ref(false) }
    const wrapper = await mountOpen()

    // $ by default: the $ lists, no floor control, no floor caption.
    expect(wrapper.text()).toContain('Singles winner')
    expect(wrapper.text()).not.toContain('Percent winner')
    expect(button(wrapper, '$1+')).toBeUndefined()
    expect(h.minPrice?.value).toBe(1)

    await button(wrapper, '% change')!.trigger('click')
    expect(wrapper.text()).toContain('Percent winner')
    expect(wrapper.text()).not.toContain('Singles winner')
    expect(wrapper.text()).toContain('items worth at least $1.00 at the start of the window')
    expect(wrapper.find('[aria-label="Minimum price at the start of the window"]').exists()).toBe(
      true,
    )

    // Picking a floor feeds the query's key ref (a refetch with `min_price`).
    await button(wrapper, '$20+')!.trigger('click')
    expect(h.minPrice?.value).toBe(20)
    expect(button(wrapper, '$20+')!.attributes('aria-pressed')).toBe('true')

    // Back to $: the floor control goes away, the $ lists return.
    await button(wrapper, '$ change')!.trigger('click')
    expect(button(wrapper, '$20+')).toBeUndefined()
    expect(wrapper.text()).toContain('Singles winner')
  })

  it('words an empty % list after the floor, not the history', async () => {
    const noPct = (): CollectionMoverList => ({ ...cardList(), pct_gainers: [], pct_losers: [] })
    h.query = {
      data: ref({ ...movers, week: noPct() }),
      isPending: ref(false),
      isError: ref(false),
    }
    const wrapper = await mountOpen()
    expect(wrapper.text()).toContain('Singles winner')

    await button(wrapper, '% change')!.trigger('click')
    expect(wrapper.text()).toContain('No price moves above this minimum for this window.')
    expect(wrapper.text()).not.toContain('Not enough price history')
    // The controls stay, so the floor can be lowered or the ranking switched back.
    expect(button(wrapper, '$1+')).toBeDefined()
    expect(button(wrapper, '$ change')).toBeDefined()

    // A window with no $ movers at all is the history's doing, in either ranking.
    await button(wrapper, '30D')!.trigger('click')
    expect(wrapper.text()).toContain('Percent winner')
    h.query = {
      data: ref({ ...movers, week: { gainers: [], losers: [], pct_gainers: [], pct_losers: [] } }),
      isPending: ref(false),
      isError: ref(false),
    }
    const empty = await mountOpen()
    await button(empty, '% change')!.trigger('click')
    expect(empty.text()).toContain('Not enough price history yet for this window.')
  })

  it('ranks sealed by % too, wording an empty sealed % list after the floor', async () => {
    h.query = { data: ref(movers), isPending: ref(false), isError: ref(false) }
    const wrapper = await mountOpen()
    await button(wrapper, 'Sealed')!.trigger('click')
    expect(wrapper.text()).toContain('Sealed winner')
    expect(wrapper.text()).not.toContain('Sealed percent winner')

    await button(wrapper, '% change')!.trigger('click')
    expect(wrapper.text()).toContain('Sealed percent winner')
    expect(wrapper.text()).not.toContain('Sealed winner')
    expect(wrapper.text()).not.toContain('Percent winner')

    // A sealed window with $ movers but nothing above the floor: the floor's wording.
    const noPct = (): CollectionSealedMoverList => ({
      ...sealedList(),
      pct_gainers: [],
      pct_losers: [],
    })
    h.query = {
      data: ref({ ...movers, sealed: { ...movers.sealed, week: noPct() } }),
      isPending: ref(false),
      isError: ref(false),
    }
    const empty = await mountOpen()
    await button(empty, 'Sealed')!.trigger('click')
    expect(empty.text()).toContain('Sealed winner')
    await button(empty, '% change')!.trigger('click')
    expect(empty.text()).toContain('No price moves above this minimum for this window.')
    expect(empty.text()).not.toContain('Not enough price history')
  })

  it('rests collapsed, then switches the gainers/losers panel between singles and sealed', async () => {
    h.query = {
      data: ref(movers),
      isPending: ref(false),
      isError: ref(false),
    }
    const wrapper = mount(CollectionMovers, {
      props: { game: 'mtg' },
      global: {
        stubs: {
          MoverRow: {
            props: ['mover'],
            template:
              '<div class="mover-stub">{{ mover.card ? mover.card.name : mover.product.name }}</div>',
          },
        },
      },
    })

    // Collapsed by default: the disclosure header alone, and the query held back.
    expect(wrapper.text()).toContain('Biggest movers')
    expect(wrapper.text()).not.toContain('Singles winner')
    expect(h.opts?.enabled?.value).toBe(false)
    const disclosure = wrapper.find('button[aria-expanded]')
    expect(disclosure.attributes('aria-expanded')).toBe('false')
    await disclosure.trigger('click')
    expect(h.opts?.enabled?.value).toBe(true)

    expect(wrapper.text()).toContain('Singles winner')
    expect(wrapper.text()).not.toContain('Sealed winner')
    expect(wrapper.text()).toContain(`as of ${asOfLabel('2026-07-10')}`)

    const day = wrapper.findAll('button').find((button) => button.text() === '1D')!
    await day.trigger('click')

    expect(wrapper.text()).toContain(`as of ${asOfLabel('2026-07-09')}`)

    const sealed = wrapper.findAll('button').find((button) => button.text() === 'Sealed')!
    await sealed.trigger('click')

    expect(wrapper.text()).toContain('Sealed winner')
    expect(wrapper.text()).not.toContain('Singles winner')
    // The 1D window survives the kind switch, so this reads the sealed day_as_of…
    expect(wrapper.text()).toContain(`as of ${asOfLabel('2026-07-08')}`)

    // …while a non-day window reads the sealed series' own as_of.
    const week = wrapper.findAll('button').find((button) => button.text() === '7D')!
    await week.trigger('click')

    expect(wrapper.text()).toContain(`as of ${asOfLabel('2026-07-11')}`)
  })
})
