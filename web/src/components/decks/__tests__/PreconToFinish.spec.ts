import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, type Ref } from 'vue'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { BuildablePreconDetail, NeededCard } from '@/lib/api'
import { makeBuildablePrecon, makeCard } from '@/test/fixtures'

// What the mocked detail read answers, and the `enabled` ref the panel hands it — the panel's
// open state, which is what keeps a page view from spending the Analytics budget.
const state = vi.hoisted(() => ({
  enabled: null as Ref<boolean> | null,
  slug: null as Ref<string> | null,
  data: undefined as BuildablePreconDetail | undefined,
  isError: false,
}))

vi.mock('@/composables/useBuildablePrecons', async () => {
  const { computed, ref } = await import('vue')
  return {
    useBuildablePreconQuery: (_game: Ref<string>, slug: Ref<string>, enabled: Ref<boolean>) => {
      state.enabled = enabled
      state.slug = slug
      return {
        data: computed(() => (enabled.value ? state.data : undefined)),
        isPending: computed(() => enabled.value && !state.data && !state.isError),
        isError: ref(state.isError),
      }
    },
  }
})

vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({
    formatUsd: (raw: string | null | undefined) => (raw == null ? null : `$${raw}`),
  }),
}))

import PreconToFinish from '../PreconToFinish.vue'

const PassThrough = defineComponent({ template: '<div><slot /></div>' })
const CardTileStub = defineComponent({
  props: ['card', 'game'],
  template: '<div class="card-tile">{{ card.name }}<slot name="badge" /></div>',
})
// The buy dialog has its own spec; this records which read it was handed.
const BuyListDialogStub = defineComponent({
  props: ['game', 'source', 'cardsOnly'],
  template: '<button data-testid="buy-all">{{ source.key.join("/") }}</button>',
})

const missing: NeededCard = {
  card: makeCard('ring-a', { name: 'Sol Ring' }),
  needed: 1,
  required: 1,
  owned: 0,
  decks: [],
  held_usd: '1.50',
  cheapest_usd: '1.00',
}

function detail(over: Partial<BuildablePreconDetail> = {}): BuildablePreconDetail {
  return {
    summary: makeBuildablePrecon('eldrazi-unbound'),
    data: [missing],
    totals: {
      cards: 30,
      copies: 30,
      held_usd: '50.00',
      held_unpriced_cards: 0,
      cheapest_usd: '41.20',
      cheapest_unpriced_cards: 0,
    },
    ...over,
  }
}

function mountPanel(hasSideboard = false) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: PassThrough }],
  })
  return mount(PreconToFinish, {
    props: { game: 'mtg', slug: 'eldrazi-unbound', hasSideboard },
    global: {
      plugins: [router],
      stubs: { CardTile: CardTileStub, BuyListDialog: BuyListDialogStub, LoadingRow: true },
    },
  })
}

function toggle(wrapper: ReturnType<typeof mountPanel>) {
  return wrapper.find('button[aria-expanded]').trigger('click')
}

beforeEach(() => {
  state.data = detail()
  state.isError = false
})

describe('PreconToFinish (issue #762)', () => {
  it('stays closed and asks nothing until opened', () => {
    const wrapper = mountPanel()
    expect(state.enabled?.value).toBe(false)
    expect(wrapper.find('button[aria-expanded]').attributes('aria-expanded')).toBe('false')
    expect(wrapper.find('.card-tile').exists()).toBe(false)
    expect(wrapper.find('[data-testid="buy-all"]').exists()).toBe(false)
  })

  it('opens onto the shortfall, its cost, the buy flow and the missing cards', async () => {
    const wrapper = mountPanel()
    await toggle(wrapper)
    expect(state.enabled?.value).toBe(true)
    expect(state.slug?.value).toBe('eldrazi-unbound')
    const text = wrapper.text()
    expect(text).toContain('82% · 12 cards + 18 basic lands to go')
    expect(text).toContain('$41.20 to finish')
    // Says what it counts, against the exact-printing chips on the list below.
    expect(text).toContain('Any printing you own counts here, foil and regular together')
    expect(text).not.toContain('sideboard')
    // The missing card through the needed list's grid, worded for a precon.
    expect(wrapper.find('.card-tile').text()).toContain('Sol Ring')
    expect(text).toContain('need 1')
    expect(text).toContain('deck runs 1 · own 0')
    expect(text).toContain('$1.50 · from $1.00')
    // The buy dialog reads this precon's buy list.
    expect(wrapper.find('[data-testid="buy-all"]').text()).toBe(
      'collection-buildable-buy-list/mtg/eldrazi-unbound',
    )
  })

  it('names the sideboard as uncounted only when the precon ships one', async () => {
    const wrapper = mountPanel(true)
    await toggle(wrapper)
    expect(wrapper.text()).toContain('the sideboard isn’t counted')
  })

  it('says a deck the collection already covers is covered, with nothing to buy', async () => {
    state.data = detail({
      summary: makeBuildablePrecon('eldrazi-unbound', {
        missing_count: 0,
        missing_cards: 0,
        nonbasic_missing_count: 0,
        share: 1,
        missing_cheapest_usd: null,
      }),
      data: [],
    })
    const wrapper = mountPanel()
    await toggle(wrapper)
    expect(wrapper.text()).toContain('Your collection already covers every card in this deck.')
    expect(wrapper.find('[data-testid="buy-all"]').exists()).toBe(false)
    expect(wrapper.find('.card-tile').exists()).toBe(false)
  })

  it('says the missing cards are unpriced rather than naming $0', async () => {
    state.data = detail({
      summary: makeBuildablePrecon('eldrazi-unbound', {
        missing_cheapest_usd: null,
        missing_unpriced_cards: 30,
      }),
    })
    const wrapper = mountPanel()
    await toggle(wrapper)
    expect(wrapper.text()).toContain('no prices for the missing cards')
    expect(wrapper.text()).not.toContain('to finish')
  })

  it('owns a failed read', async () => {
    state.data = undefined
    state.isError = true
    const wrapper = mountPanel()
    await toggle(wrapper)
    expect(wrapper.text()).toContain("Couldn't compare this deck with your collection")
  })
})
