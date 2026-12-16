import { describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { BinderSlot } from '@/lib/api'
import { makeCard } from '@/test/fixtures'
import BinderSlotCell from '../BinderSlotCell.vue'

// One pocket: empty → "add" (owner) or nothing (public); filled → foil chip, the warning
// badge only when the owner's linked binder flags the copy, a link to the card when public;
// while a card is picked up, every other pocket lands it.
vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({ formatUsd: (amount: string | null) => (amount ? `$${amount}` : null) }),
}))

function pocket(over: Partial<BinderSlot> = {}): BinderSlot {
  return {
    position: 4,
    foil: false,
    card: makeCard('sol', { name: 'Sol Ring' }),
    price_usd: '1.50',
    missing_from_collection: false,
    ...over,
  }
}

async function render(props: Record<string, unknown>) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:p(.*)*', component: { template: '<div />' } }],
  })
  const wrapper = mount(BinderSlotCell, {
    props: { game: 'mtg', position: 4, ...props },
    global: { plugins: [router], stubs: { CardImage: true } },
  })
  await router.isReady()
  return wrapper
}

describe('BinderSlotCell', () => {
  it('an empty owner pocket asks for a card', async () => {
    const wrapper = await render({})
    await wrapper.get('button[aria-label="Add a card to Slot 5"]').trigger('click')
    expect(wrapper.emitted('add')).toEqual([[4]])
  })

  it('an empty public pocket has no control', async () => {
    const wrapper = await render({ readonly: true })
    expect(wrapper.find('button').exists()).toBe(false)
  })

  it('shows the foil chip, the price and the not-in-collection badge', async () => {
    const wrapper = await render({
      pocket: pocket({ foil: true, missing_from_collection: true }),
    })
    const text = wrapper.text()
    expect(text).toContain('Foil')
    expect(text).toContain('$1.50')
    expect(text).toContain('Not in collection')
  })

  it('never shows the badge on a public (null) reading, and links the card', async () => {
    const wrapper = await render({
      pocket: pocket({ missing_from_collection: null }),
      readonly: true,
    })
    expect(wrapper.text()).not.toContain('Not in collection')
    expect(wrapper.get('a').attributes('href')).toBe('/cards/mtg/cards/sol')
  })

  it('lands a picked-up card here, as a swap when filled', async () => {
    const wrapper = await render({ pocket: pocket(), moving: 1 })
    const target = wrapper.get('button[aria-label="Move here — Slot 5 (swap)"]')
    await target.trigger('click')
    expect(wrapper.emitted('drop')).toEqual([[4]])
  })

  it('a drag picks the card up without the toggle and reports its end', async () => {
    const wrapper = await render({ pocket: pocket(), moving: 4 })
    const card = wrapper.get('[draggable="true"]')
    await card.trigger('dragstart')
    // Never `pickUp` (which toggles move mode off for the card already picked up).
    expect(wrapper.emitted('dragStart')).toEqual([[4]])
    expect(wrapper.emitted('pickUp')).toBeUndefined()
    await card.trigger('dragend')
    expect(wrapper.emitted('dragEnd')).toEqual([[]])
  })

  it('placeholders an orphaned slot', async () => {
    const wrapper = await render({ pocket: pocket({ card: null, price_usd: null }) })
    expect(wrapper.text()).toContain('No longer in the catalog')
  })

  it('ghosts a reserved pocket with its number and name, and offers place / clear', async () => {
    const card = makeCard('drake', { name: 'Blue Drake', collector_number: '2' })
    const wrapper = await render({ reserved: { position: 4, card } })
    const trigger = wrapper.get('[data-reserved]')
    expect(trigger.attributes('aria-label')).toBe('Gap for #2 Blue Drake — Slot 5, actions')
    expect(wrapper.text()).toContain('#2 Blue Drake')
    // Not an empty pocket's add button, and no price.
    expect(wrapper.find('button[aria-label="Add a card to Slot 5"]').exists()).toBe(false)
  })

  it('a reserved pocket still takes a picked-up card', async () => {
    const card = makeCard('drake', { name: 'Blue Drake' })
    const wrapper = await render({ reserved: { position: 4, card }, moving: 1 })
    await wrapper.get('button[aria-label="Move here — Slot 5"]').trigger('click')
    expect(wrapper.emitted('drop')).toEqual([[4]])
  })
})
