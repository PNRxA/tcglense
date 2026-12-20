import { describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { BinderReservedSlot, BinderSlot } from '@/lib/api'
import { makeCard } from '@/test/fixtures'
import BinderCoverPage from '../BinderCoverPage.vue'
import BinderSlotCell from '../BinderSlotCell.vue'

// The front cover's pockets are pockets: a filled one shows its card, a reserved one is the
// gap's ghost (the owner's read hands the reserved map in), an empty one asks for a card — and
// every event a page cell raises (the gap's fill / reserve-for-another / clear included) is
// forwarded unchanged.
vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({ formatUsd: (amount: string | null) => (amount ? `$${amount}` : null) }),
}))

const sol = makeCard('sol', { name: 'Sol Ring' })
const drake = makeCard('drake', { name: 'Blue Drake' })

function filled(position: number): BinderSlot {
  return { position, foil: false, card: sol, price_usd: null, missing_from_collection: false }
}

async function render(props: Record<string, unknown> = {}) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:p(.*)*', component: { template: '<div />' } }],
  })
  const reserved: BinderReservedSlot = { position: -2, card: drake, fill_copy: null }
  const wrapper = mount(BinderCoverPage, {
    props: {
      game: 'mtg',
      binder: { name: 'Showcase', color: '#64748b', rows: 3, cols: 3, cover_slots: 3 },
      bySlot: new Map([[-1, filled(-1)]]),
      reservedBySlot: new Map([[-2, reserved]]),
      ...props,
    },
    global: { plugins: [router], stubs: { CardImage: true } },
  })
  await router.isReady()
  return wrapper
}

function cell(wrapper: Awaited<ReturnType<typeof render>>, position: number) {
  return wrapper.get(`[data-slot-position="${position}"]`)
}

describe('BinderCoverPage', () => {
  it('draws a filled, a reserved and an empty cover pocket', async () => {
    const wrapper = await render()
    expect(
      cell(wrapper, -1).find('[aria-label="Sol Ring — Cover pocket 1, actions"]').exists(),
    ).toBe(true)
    const gap = cell(wrapper, -2).find('[data-reserved]')
    expect(gap.exists()).toBe(true)
    expect(gap.attributes('aria-label')).toContain('Blue Drake')
    expect(gap.attributes('aria-label')).toContain('Cover pocket 2')
    expect(cell(wrapper, -3).find('[aria-label="Add a card to Cover pocket 3"]').exists()).toBe(
      true,
    )
  })

  it('forwards every pocket event, the gap actions included', async () => {
    const wrapper = await render()
    const cells = wrapper.findAllComponents(BinderSlotCell)
    const gap = cells.find((c) => c.props('position') === -2)!
    expect(gap.props('reserved')).toEqual({ position: -2, card: drake, fill_copy: null })
    gap.vm.$emit('fill', -2)
    gap.vm.$emit('reserve', -2)
    gap.vm.$emit('clear', -2)
    gap.vm.$emit('add', -2)
    gap.vm.$emit('drop', -2)
    expect(wrapper.emitted('fill')).toEqual([[-2]])
    expect(wrapper.emitted('reserve')).toEqual([[-2]])
    expect(wrapper.emitted('clear')).toEqual([[-2]])
    expect(wrapper.emitted('add')).toEqual([[-2]])
    expect(wrapper.emitted('drop')).toEqual([[-2]])
  })

  it('marks a reserved cover pocket the fill can cover "In collection"', async () => {
    const fillable: BinderReservedSlot = {
      position: -2,
      card: drake,
      fill_copy: { card_id: 'drake', foil: false },
    }
    const wrapper = await render({ reservedBySlot: new Map([[-2, fillable]]) })
    const gap = cell(wrapper, -2)
    expect(gap.find('[data-reserved]').attributes('data-fillable')).toBe('')
    expect(gap.get('[data-testid="binder-slot-fillable"]').text()).toBe('In collection')
    expect(gap.find('[data-reserved]').attributes('aria-label')).toContain('in your collection')
    const ghost = wrapper.findAllComponents(BinderSlotCell).find((c) => c.props('position') === -2)!
    expect(ghost.props('reserved')).toEqual(fillable)
    ghost.vm.$emit('fill', -2)
    expect(wrapper.emitted('fill')).toEqual([[-2]])
  })

  it('shows no gap without the reserved map (a public read carries none)', async () => {
    const wrapper = await render({ reservedBySlot: undefined, readonly: true })
    expect(wrapper.find('[data-reserved]').exists()).toBe(false)
  })
})
