import { describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { BinderSlot } from '@/lib/api'
import type { SlotOwnership } from '@/lib/binderOwnership'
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

  // A signed-in visitor on someone else's public binder: their own copies of the printing.
  function owned(over: Partial<SlotOwnership> = {}): SlotOwnership {
    return { owned: 3, nonFoil: 1, foil: 2, slotFoil: false, inFinish: true, ...over }
  }

  it('shows the you-own chip with the finish split for tooltips and screen readers', async () => {
    const wrapper = await render({ pocket: pocket(), readonly: true, owned: owned() })
    const chip = wrapper.get('[data-testid="binder-slot-owned"]')
    expect(chip.text()).toBe('You own 3: 1 non-foil, 2 foil')
    expect(chip.get('.sr-only').text()).toBe(': 1 non-foil, 2 foil')
    // The chip passes input through to the card link (which carries the tooltip) and stays on
    // one line within the pocket.
    expect(chip.attributes('title')).toBeUndefined()
    expect(chip.classes()).not.toContain('pointer-events-auto')
    expect(chip.classes()).toContain('truncate')
    expect(wrapper.get('a').attributes('title')).toBe(
      'Your collection holds 3 copies of this printing — 1 non-foil, 2 foil',
    )
    expect(chip.attributes('aria-hidden')).toBeUndefined()
  })

  it('leaves the card link untitled without an ownership chip', async () => {
    const wrapper = await render({ pocket: pocket(), readonly: true })
    expect(wrapper.get('a').attributes('title')).toBeUndefined()
  })

  it("names the other finish when none is held in the slot's", async () => {
    const foilSlot = await render({
      pocket: pocket({ foil: true }),
      readonly: true,
      owned: owned({ owned: 1, nonFoil: 1, foil: 0, slotFoil: true, inFinish: false }),
    })
    expect(foilSlot.get('[data-testid="binder-slot-owned"]').text()).toContain(
      'You own 1 · non-foil',
    )
    const plainSlot = await render({
      pocket: pocket(),
      readonly: true,
      owned: owned({ owned: 2, nonFoil: 0, foil: 2, inFinish: false }),
    })
    expect(plainSlot.get('[data-testid="binder-slot-owned"]').text()).toContain('You own 2 · foil')
  })

  it('shows no chip without an overlay or when the viewer owns none', async () => {
    const none = await render({ pocket: pocket(), readonly: true })
    expect(none.find('[data-testid="binder-slot-owned"]').exists()).toBe(false)
    const zero = await render({
      pocket: pocket(),
      readonly: true,
      owned: owned({ owned: 0, nonFoil: 0, foil: 0, inFinish: false }),
    })
    expect(zero.find('[data-testid="binder-slot-owned"]').exists()).toBe(false)
  })

  it('placeholders an orphaned slot', async () => {
    const wrapper = await render({ pocket: pocket({ card: null, price_usd: null }) })
    expect(wrapper.text()).toContain('No longer in the catalog')
  })

  it('ghosts a reserved pocket with its number and name, and offers place / clear', async () => {
    const card = makeCard('drake', { name: 'Blue Drake', collector_number: '2' })
    const wrapper = await render({ reserved: { position: 4, card, fill_copy: null } })
    const trigger = wrapper.get('[data-reserved]')
    expect(trigger.attributes('aria-label')).toBe('Gap for #2 Blue Drake — Slot 5, actions')
    expect(wrapper.text()).toContain('#2 Blue Drake')
    // Not an empty pocket's add button, and no price.
    expect(wrapper.find('button[aria-label="Add a card to Slot 5"]').exists()).toBe(false)
    expect(wrapper.find('[data-testid="binder-slot-fillable"]').exists()).toBe(false)
    expect(trigger.attributes('data-fillable')).toBeUndefined()
  })

  it('marks a reserved pocket the collection can fill', async () => {
    const card = makeCard('drake', { name: 'Blue Drake', collector_number: '2' })
    const wrapper = await render({
      reserved: { position: 4, card, fill_copy: { card_id: card.id, foil: false } },
    })
    const trigger = wrapper.get('[data-reserved]')
    expect(trigger.attributes('aria-label')).toBe(
      'Gap for #2 Blue Drake — Slot 5, in your collection, actions',
    )
    expect(trigger.attributes('data-fillable')).toBe('')
    expect(trigger.attributes('title')).toContain('free copy')
    expect(wrapper.get('[data-testid="binder-slot-fillable"]').text()).toBe('In collection')
  })

  it('a reserved pocket still takes a picked-up card', async () => {
    const card = makeCard('drake', { name: 'Blue Drake' })
    const wrapper = await render({ reserved: { position: 4, card, fill_copy: null }, moving: 1 })
    await wrapper.get('button[aria-label="Move here — Slot 5"]').trigger('click')
    expect(wrapper.emitted('drop')).toEqual([[4]])
  })

  it('names a cover pocket as such (a negative position)', async () => {
    const empty = await render({ position: -2 })
    expect(empty.get('button').attributes('aria-label')).toBe('Add a card to Cover pocket 2')
    const filled = await render({ position: -1, pocket: pocket({ position: -1 }), moving: 4 })
    expect(filled.get('button').attributes('aria-label')).toBe('Move here — Cover pocket 1 (swap)')
  })
})
