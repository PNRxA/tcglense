import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import type { DeckRotation } from '@/lib/api'
import DeckRotationNotice from '../DeckRotationNotice.vue'

function rotation(count: number): DeckRotation {
  const cards = Array.from({ length: count }, (_, i) => ({
    card_id: `c${i}`,
    name: `Card ${i}`,
    quantity: 2,
  }))
  return {
    rotates_on: '2030-02-03',
    sets: [
      { code: 'aaa', name: 'Alpha Set' },
      { code: 'bbb', name: 'Beta Set' },
    ],
    cards,
    copies: count * 2,
    card_ids: cards.map((card) => card.card_id),
  }
}

describe('DeckRotationNotice', () => {
  it('names the cards, the date and the sets in the warning tone, never as illegal', () => {
    const wrapper = mount(DeckRotationNotice, { props: { rotation: rotation(2) } })
    expect(wrapper.text()).toContain('2 cards (4 copies) leave Standard on February 3, 2030')
    expect(wrapper.text()).toContain('Sets leaving: Alpha Set and Beta Set.')
    expect(wrapper.findAll('li').map((li) => li.text())).toEqual(['2×Card 0', '2×Card 1'])
    expect(wrapper.classes()).toContain('border-warning/40')
    expect(wrapper.html()).not.toContain('destructive')
    expect(wrapper.text().toLowerCase()).not.toContain('legal')
    expect(wrapper.find('button').exists()).toBe(false)
  })

  it('rests at eight cards and opens to the rest', async () => {
    const wrapper = mount(DeckRotationNotice, { props: { rotation: rotation(11) } })
    const toggle = wrapper.get('button')
    expect(wrapper.findAll('li')).toHaveLength(8)
    expect(toggle.text()).toBe('…and 3 more')
    expect(toggle.attributes('aria-expanded')).toBe('false')
    await toggle.trigger('click')
    expect(wrapper.findAll('li')).toHaveLength(11)
    expect(toggle.text()).toBe('Show fewer')
    expect(toggle.attributes('aria-expanded')).toBe('true')
  })
})
