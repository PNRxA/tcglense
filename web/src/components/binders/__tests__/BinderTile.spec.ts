import { describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import BinderTile from '../BinderTile.vue'
import type { Binder } from '@/lib/api'
import { makeCard } from '@/test/fixtures'

// The shelf tile: the owner's reading names the kind and the public flag; the public
// (someone else's) reading names the game instead and never the collection. The ink follows
// the cover, and an unpriced binder shows no value rather than $0.
vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({ formatUsd: (amount: string | null) => (amount ? `$${amount}` : null) }),
}))

function binder(over: Partial<Binder> = {}): Binder {
  return {
    id: 3,
    game: 'mtg',
    name: 'Trades',
    description: null,
    color: '#1f2937',
    rows: 3,
    cols: 3,
    cover_slots: 0,
    linked: true,
    is_public: true,
    card_count: 2,
    value_usd: '4.50',
    preview: [{ position: 0, foil: false, card: makeCard('a') }],
    created_at: '2024-01-01T00:00:00Z',
    updated_at: '2024-01-01T00:00:00Z',
    ...over,
  }
}

async function render(props: { binder: Binder; readonly?: boolean }) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:p(.*)*', component: { template: '<div />' } }],
  })
  const wrapper = mount(BinderTile, {
    props: { to: '/binders/mtg/3', ...props },
    global: { plugins: [router], stubs: { CardImage: true } },
  })
  await router.isReady()
  return wrapper
}

describe('BinderTile', () => {
  it('shows the kind, public flag, count and value for the owner', async () => {
    const wrapper = await render({ binder: binder() })
    const text = wrapper.text()
    expect(text).toContain('Trades')
    expect(text).toContain('Linked to collection')
    expect(text).toContain('Public')
    expect(text).toContain('2 cards')
    expect(text).toContain('$4.50')
    expect(wrapper.get('a').attributes('href')).toBe('/binders/mtg/3')
  })

  it('reads standalone and omits an unpriced value', async () => {
    const wrapper = await render({ binder: binder({ linked: false, value_usd: null }) })
    expect(wrapper.text()).toContain('Standalone')
    expect(wrapper.text()).not.toContain('$')
  })

  it('public reading names the game, never the collection', async () => {
    const wrapper = await render({ binder: binder(), readonly: true })
    const text = wrapper.text()
    expect(text).toContain('mtg')
    expect(text).not.toContain('collection')
    expect(text).not.toContain('Public')
  })

  it('inks the cover for contrast', async () => {
    const dark = await render({ binder: binder({ color: '#1f2937' }) })
    expect(dark.get('[data-testid="binder-cover"]').attributes('style')).toContain(
      'color: rgb(255, 255, 255)',
    )
    const light = await render({ binder: binder({ color: '#f5f5f4' }) })
    expect(light.get('[data-testid="binder-cover"]').attributes('style')).toContain(
      'color: rgb(15, 23, 42)',
    )
  })

  it('fans the first cards when the preview is the pages', async () => {
    const wrapper = await render({ binder: binder({ cover_slots: 2 }) })
    expect(wrapper.find('[data-testid="binder-cover-window"]').exists()).toBe(false)
    expect(wrapper.findAll('card-image-stub')).toHaveLength(1)
  })

  it("shows the cover's display window when the preview leads with cover pockets", async () => {
    const wrapper = await render({
      binder: binder({
        cover_slots: 4,
        preview: [
          { position: -1, foil: false, card: makeCard('a') },
          { position: -3, foil: true, card: makeCard('b') },
        ],
      }),
    })
    const window = wrapper.get('[data-testid="binder-cover-window"]')
    const pockets = window.findAll('[data-cover-pocket]')
    // Every pocket is drawn, in its 2 × 2 layout; the empty ones as empty windows.
    expect(pockets.map((p) => p.attributes('data-cover-pocket'))).toEqual(['1', '2', '3', '4'])
    expect(pockets.map((p) => p.find('card-image-stub').exists())).toEqual([
      true,
      false,
      true,
      false,
    ])
    expect(window.find('.grid').attributes('style')).toContain('repeat(2,')
  })
})
