import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import type { Card, DraftCardView } from '@/lib/api'
import DraftPackGrid from '../DraftPackGrid.vue'

// The pick affordance: one press selects, a second press on the same card (or "Pick") takes
// it, and nothing is pressable while a pick is in flight — so a stray tap never spends a pick.

function view(name: string, foil = false): DraftCardView {
  return { card: { id: name, name, has_image: false } as Card, foil }
}

const pack = [view('Lightning Bolt'), view('Counterspell', true), view('Giant Growth')]

function mountGrid(props: { selected?: number | null; busy?: boolean } = {}) {
  return mount(DraftPackGrid, {
    props: { game: 'mtg', pack, selected: null, ...props },
    global: { stubs: { CardImage: true } },
  })
}

describe('DraftPackGrid', () => {
  it('selects on the first press and picks on a second press of the same card', async () => {
    const wrapper = mountGrid()
    await wrapper.get('[data-testid="draft-pack-card-1"]').trigger('click')
    expect(wrapper.emitted('select')).toEqual([[1]])
    expect(wrapper.emitted('pick')).toBeUndefined()

    await wrapper.setProps({ selected: 1 })
    expect(wrapper.get('[data-testid="draft-pack-card-1"]').attributes('aria-pressed')).toBe('true')
    await wrapper.get('[data-testid="draft-pack-card-1"]').trigger('click')
    expect(wrapper.emitted('pick')).toEqual([[1]])
  })

  it('picks the selection from the Pick button, which waits for a selection', async () => {
    const wrapper = mountGrid()
    expect(wrapper.get('[data-testid="draft-pick-button"]').attributes('disabled')).toBeDefined()
    await wrapper.setProps({ selected: 2 })
    expect(wrapper.text()).toContain('Selected: Giant Growth')
    await wrapper.get('[data-testid="draft-pick-button"]').trigger('click')
    expect(wrapper.emitted('pick')).toEqual([[2]])
  })

  it('marks a foil with the foil chip and in its accessible name', () => {
    const wrapper = mountGrid()
    const foil = wrapper.get('[data-testid="draft-pack-card-1"]')
    expect(foil.attributes('aria-label')).toBe('Counterspell, foil')
    expect(foil.find('.text-foil').exists()).toBe(true)
    expect(wrapper.get('[data-testid="draft-pack-card-0"]').find('.text-foil').exists()).toBe(false)
  })

  it('is inert while a pick is in flight', async () => {
    const wrapper = mountGrid({ selected: 0, busy: true })
    await wrapper.get('[data-testid="draft-pack-card-0"]').trigger('click')
    await wrapper.get('[data-testid="draft-pick-button"]').trigger('click')
    expect(wrapper.emitted('pick')).toBeUndefined()
    expect(wrapper.emitted('select')).toBeUndefined()
    expect(wrapper.text()).toContain('Picking…')
    // Inert without the native `disabled`, which would blur the focused card.
    const card = wrapper.get('[data-testid="draft-pack-card-0"]')
    expect(card.attributes('disabled')).toBeUndefined()
    expect(card.attributes('aria-disabled')).toBe('true')
  })

  it('puts focus on the next pack after a pick made from the keyboard', async () => {
    const wrapper = mount(DraftPackGrid, {
      props: { game: 'mtg', pack, selected: 1 },
      global: { stubs: { CardImage: true } },
      attachTo: document.body,
    })
    const chosen = wrapper.get('[data-testid="draft-pack-card-1"]')
    ;(chosen.element as HTMLElement).focus()
    await chosen.trigger('click')
    expect(wrapper.emitted('pick')).toEqual([[1]])
    // The next pack arrives as new buttons; focus lands on its first card, not <body>.
    await wrapper.setProps({ pack: [view('Shock'), view('Opt')], selected: null })
    await new Promise((resolve) => setTimeout(resolve))
    expect(document.activeElement).toBe(wrapper.get('[data-testid="draft-pack-card-0"]').element)
    // An empty pack (the draft just finished) focuses the heading instead.
    ;(wrapper.get('[data-testid="draft-pack-card-0"]').element as HTMLElement).focus()
    await wrapper.setProps({ selected: 0 })
    await wrapper.get('[data-testid="draft-pick-button"]').trigger('click')
    await wrapper.setProps({ pack: [], selected: null })
    await new Promise((resolve) => setTimeout(resolve))
    expect(document.activeElement?.id).toBe('draft-pack-heading')
    wrapper.unmount()
  })
})
