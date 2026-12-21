import { afterEach, describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { createPinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { BinderDetail, BinderSlot } from '@/lib/api'
import { makeCard } from '@/test/fixtures'
import BinderSpread from '../BinderSpread.vue'

// The open binder in rearrange mode: while a landing spot is picked, a page pocket's own
// controls (menu, add button, drag) are out of reach — they would end the mode and drop a
// selection spanning pages — and only the landing overlays act; and the pages up to the
// furthest landing can be turned to.

vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({ formatUsd: (amount: string | null) => (amount ? `$${amount}` : null) }),
}))

function slot(position: number, name: string): BinderSlot {
  return {
    position,
    foil: false,
    card: makeCard(name.toLowerCase().replace(/ /g, '-'), { name }),
    price_usd: null,
    missing_from_collection: false,
  }
}

/** A 1 × 2 binder: cards at 0 and 1, an empty page after. */
const binder: Pick<
  BinderDetail,
  'name' | 'rows' | 'cols' | 'cover_slots' | 'color' | 'slots' | 'reserved'
> = {
  name: 'Art',
  rows: 1,
  cols: 2,
  cover_slots: 0,
  color: '#334155',
  slots: [slot(0, 'Sol Ring'), slot(1, 'Mox Pearl')],
  reserved: [],
}

async function render(props: Record<string, unknown>) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:p(.*)*', component: { template: '<div />' } }],
  })
  await router.push('/binders/mtg/1')
  await router.isReady()
  return mount(BinderSpread, {
    props: { game: 'mtg', binder, ...props },
    global: { plugins: [router, createPinia()], stubs: { CardImage: true } },
    attachTo: document.body,
  })
}

afterEach(() => document.body.replaceChildren())

describe('BinderSpread while a landing spot is picked', () => {
  it('in rearrange mode leaves only the landing overlays actionable', async () => {
    const wrapper = await render({
      selecting: true,
      picking: true,
      selected: new Set([0]),
      // Only slot 1 is a landing spot.
      landing: (p: number) => (p === 1 ? { label: 'Insert here', aria: 'Insert here' } : null),
    })
    // No selection toggles while picking, and no pocket's own control is reachable.
    expect(wrapper.find('[data-select]').exists()).toBe(false)
    const cells = wrapper.findAll('[data-slot-position]')
    expect(cells.length).toBeGreaterThan(0)
    for (const cell of cells) expect(cell.find('[inert]').exists()).toBe(true)
    for (const card of wrapper.findAll('[draggable]')) {
      expect(card.attributes('draggable')).toBe('false')
    }
    const menus = wrapper.findAll('[aria-label$=", actions"]')
    expect(menus.length).toBe(2)
    for (const menu of menus) expect(menu.element.closest('[inert]')).not.toBeNull()
    // The one landing overlay lands; nothing picks a card up.
    await wrapper.get('[data-landing]').trigger('click')
    expect(wrapper.emitted('drop')).toEqual([[1]])
    await wrapper.findAll('[draggable]')[0]!.trigger('dragstart')
    expect(wrapper.emitted('dragStart')).toBeUndefined()
    expect(wrapper.emitted('pickUp')).toBeUndefined()
  })

  it('outside rearrange mode the pockets stay live', async () => {
    const wrapper = await render({})
    expect(wrapper.find('[inert]').exists()).toBe(false)
    expect(wrapper.findAll('[draggable]')[0]!.attributes('draggable')).toBe('true')
  })

  it("turns to the pages up to the picked target's furthest landing", async () => {
    const wrapper = await render({ picking: true, reach: 9 })
    // Two cards on page 1 → two pages usually; slot 9 sits on page 5.
    expect(wrapper.text()).toContain('Page 1 of 5')
    await wrapper.setProps({ picking: false, reach: null })
    expect(wrapper.text()).toContain('Page 1 of 2')
  })
})
