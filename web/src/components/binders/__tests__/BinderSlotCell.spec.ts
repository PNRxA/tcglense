import { afterEach, describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { BinderSlot } from '@/lib/api'
import type { SlotOwnership } from '@/lib/binderOwnership'
import { moveLanding } from '@/lib/binderArrange'
import { makeCard } from '@/test/fixtures'
import BinderSlotCell from '../BinderSlotCell.vue'

// One pocket: empty → "add" (owner) or nothing (public); filled → foil chip, the warning
// badge only when the owner's linked binder flags the copy, a link to the card when public
// (opening the shared card modal, like the owner's "View card"); while a card is picked up,
// every other pocket lands it.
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

let lastRouter: ReturnType<typeof createRouter> | null = null

// Mounted on the public binder's route (no `:game` param) at `?page=2`, so a modal open shows
// both the carried game and the spread's page surviving it.
async function render(props: Record<string, unknown>) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:p(.*)*', component: { template: '<div />' } }],
  })
  await router.push('/u/alice-0001/binders/5?page=2')
  await router.isReady()
  lastRouter = router
  const wrapper = mount(BinderSlotCell, {
    props: { game: 'mtg', position: 4, ...props },
    global: { plugins: [router], stubs: { CardImage: true } },
    attachTo: document.body,
  })
  return wrapper
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0))

/** Open a pocket's actions menu and click the item whose label includes `label`. */
async function pick(trigger: HTMLElement, label: string) {
  trigger.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
  await settle()
  const item = Array.from(document.body.querySelectorAll<HTMLElement>('[role="menuitem"]')).find(
    (node) => node.textContent?.includes(label),
  )
  if (!item) throw new Error(`no menu item matching "${label}"`)
  item.click()
  await settle()
}

afterEach(() => document.body.replaceChildren())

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

  it('a public pocket opens the card in the modal over the binder, keeping its page', async () => {
    const wrapper = await render({ pocket: pocket(), readonly: true })
    await wrapper.get('a').trigger('click', { button: 0 })
    await settle()
    const route = lastRouter!.currentRoute.value
    expect(route.path).toBe('/u/alice-0001/binders/5')
    expect(route.query).toMatchObject({ page: '2', card: 'sol', game: 'mtg' })
  })

  it('the owner\'s "View card" opens the modal instead of leaving the binder', async () => {
    const wrapper = await render({ pocket: pocket() })
    const trigger = wrapper.get('[aria-label="Sol Ring — Slot 5, actions"]')
    await pick(trigger.element as HTMLElement, 'View card')
    const route = lastRouter!.currentRoute.value
    expect(route.path).toBe('/u/alice-0001/binders/5')
    expect(route.query).toMatchObject({ page: '2', card: 'sol' })
  })

  it('a reserved gap\'s "View card" opens the card it waits for in the modal', async () => {
    const card = makeCard('drake', { name: 'Blue Drake', collector_number: '2' })
    const wrapper = await render({ reserved: { position: 4, card, fill_copy: null } })
    await pick(wrapper.get('[data-reserved]').element as HTMLElement, 'View card')
    expect(lastRouter!.currentRoute.value.query).toMatchObject({ page: '2', card: 'drake' })
  })

  it('lands a picked-up card here, as a swap when filled', async () => {
    const landing = moveLanding(1, 4, true, 'swap')
    const wrapper = await render({ pocket: pocket(), moving: 1, landing })
    const target = wrapper.get('button[aria-label="Move here — Slot 5 (swap)"]')
    expect(target.text()).toBe('Swap')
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
    const wrapper = await render({
      reserved: { position: 4, card, fill_copy: null },
      moving: 1,
      landing: moveLanding(1, 4, false, 'swap'),
    })
    await wrapper.get('button[aria-label="Move here — Slot 5"]').trigger('click')
    expect(wrapper.emitted('drop')).toEqual([[4]])
  })

  it('names a cover pocket as such (a negative position)', async () => {
    const empty = await render({ position: -2 })
    expect(empty.get('button').attributes('aria-label')).toBe('Add a card to Cover pocket 2')
    // Insert mode never reaches the cover: the landing spot says it swaps.
    const filled = await render({
      position: -1,
      pocket: pocket({ position: -1 }),
      moving: 4,
      landing: moveLanding(4, -1, true, 'insert'),
    })
    expect(filled.get('button').attributes('aria-label')).toBe('Move here — Cover pocket 1 (swap)')
  })

  it('an insert landing spot says so and lands the card', async () => {
    const wrapper = await render({
      pocket: pocket(),
      moving: 9,
      landing: moveLanding(9, 4, true, 'insert'),
    })
    const target = wrapper.get('[data-landing]')
    expect(target.attributes('aria-label')).toBe('Insert here — Slot 5')
    expect(target.text()).toBe('Insert here')
    await target.trigger('click')
    expect(wrapper.emitted('drop')).toEqual([[4]])
  })

  it('a pocket with no landing spot takes no click and no drop while a card is moving', async () => {
    const wrapper = await render({ pocket: pocket(), moving: 4, landing: null })
    expect(wrapper.find('[data-landing]').exists()).toBe(false)
    const over = new Event('dragover', { cancelable: true })
    wrapper.get('[data-slot-position]').element.dispatchEvent(over)
    expect(over.defaultPrevented).toBe(false)
  })

  it('a landing spot accepts a dragged card', async () => {
    const wrapper = await render({ moving: 2, landing: moveLanding(2, 4, false, 'swap') })
    const over = new Event('dragover', { cancelable: true })
    wrapper.get('[data-slot-position]').element.dispatchEvent(over)
    expect(over.defaultPrevented).toBe(true)
    await wrapper.get('[data-slot-position]').trigger('drop')
    expect(wrapper.emitted('drop')).toEqual([[4]])
  })

  it('offers the rearranging shortcuts on a page card, never on a cover card', async () => {
    const wrapper = await render({ pocket: pocket() })
    const trigger = wrapper.get('[aria-label="Sol Ring — Slot 5, actions"]')
    await pick(trigger.element as HTMLElement, 'Shift from here')
    expect(wrapper.emitted('shiftFrom')).toEqual([[4]])
    await pick(trigger.element as HTMLElement, 'Add an empty pocket here')
    expect(wrapper.emitted('insertPocket')).toEqual([[4]])
    await pick(trigger.element as HTMLElement, 'Remove and close up')
    expect(wrapper.emitted('closeUp')).toEqual([[4]])
    document.body.replaceChildren()

    const cover = await render({ position: -1, pocket: pocket({ position: -1 }) })
    const coverTrigger = cover.get('[aria-label="Sol Ring — Cover pocket 1, actions"]')
    coverTrigger.element.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }),
    )
    await settle()
    const items = Array.from(document.body.querySelectorAll('[role="menuitem"]')).map(
      (n) => n.textContent ?? '',
    )
    expect(items.some((t) => t.includes('Move…'))).toBe(true)
    expect(items.some((t) => t.includes('Shift from here'))).toBe(false)
    expect(items.some((t) => t.includes('close up'))).toBe(false)
  })

  it("offers a gap's shortcuts, clearing it with close-up", async () => {
    const card = makeCard('drake', { name: 'Blue Drake', collector_number: '2' })
    const wrapper = await render({ reserved: { position: 4, card, fill_copy: null } })
    const trigger = wrapper.get('[data-reserved]').element as HTMLElement
    await pick(trigger, 'Clear and close up')
    expect(wrapper.emitted('closeUp')).toEqual([[4]])
    await pick(trigger, 'Shift from here')
    expect(wrapper.emitted('shiftFrom')).toEqual([[4]])
  })

  it('in rearrange mode a pocket is one selection toggle, its menu out of reach', async () => {
    const wrapper = await render({ pocket: pocket(), selectable: true })
    const toggle = wrapper.get('[data-select]')
    expect(toggle.attributes('aria-pressed')).toBe('false')
    expect(toggle.attributes('aria-label')).toBe('Select Slot 5 — Sol Ring')
    await toggle.trigger('click', { shiftKey: true })
    expect(wrapper.emitted('toggle')).toEqual([[4, true]])
    expect(wrapper.get('[inert]').find('[aria-label="Sol Ring — Slot 5, actions"]').exists()).toBe(
      true,
    )
    expect(wrapper.get('[draggable]').attributes('draggable')).toBe('false')
    await wrapper.setProps({ selected: true })
    expect(wrapper.get('[data-select]').attributes('aria-pressed')).toBe('true')
  })

  it('names an empty pocket and a gap for selection', async () => {
    const empty = await render({ selectable: true })
    expect(empty.get('[data-select]').attributes('aria-label')).toBe('Select Slot 5 — Empty pocket')
    const card = makeCard('drake', { name: 'Blue Drake', collector_number: '2' })
    const gap = await render({ selectable: true, reserved: { position: 4, card, fill_copy: null } })
    expect(gap.get('[data-select]').attributes('aria-label')).toBe(
      'Select Slot 5 — Gap for #2 Blue Drake',
    )
  })

  it('a locked (cover) pocket in rearrange mode is inert', async () => {
    const wrapper = await render({ position: -1, locked: true })
    expect(wrapper.find('[data-select]').exists()).toBe(false)
    expect(wrapper.get('[inert]').classes()).toContain('opacity-50')
  })

  it('frozen while a landing spot is picked: only the landing overlay acts', async () => {
    const wrapper = await render({ pocket: pocket(), frozen: true, selected: true })
    // Not dimmed, but nothing under it is reachable or draggable.
    const inert = wrapper.get('[inert]')
    expect(inert.classes()).not.toContain('opacity-50')
    expect(inert.find('[aria-label="Sol Ring — Slot 5, actions"]').exists()).toBe(true)
    expect(wrapper.get('[draggable]').attributes('draggable')).toBe('false')
    await wrapper.get('[draggable]').trigger('dragstart')
    expect(wrapper.emitted('dragStart')).toBeUndefined()
    await wrapper.setProps({ landing: { label: 'Shift here', aria: 'Shift here — Slot 5' } })
    await wrapper.get('[data-landing]').trigger('click')
    expect(wrapper.emitted('drop')).toEqual([[4]])
  })
})
