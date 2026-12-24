import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import FilterFields from '../filters/FilterFields.vue'

function mountFields(query = '') {
  const wrapper = mount(FilterFields, {
    props: {
      modelValue: query,
      'onUpdate:modelValue': (next: string) => wrapper.setProps({ modelValue: next }),
    },
    global: { stubs: { TagFilter: true } },
    attachTo: document.body,
  })
  return wrapper
}
const query = (wrapper: ReturnType<typeof mountFields>) => wrapper.props('modelValue')
const more = (wrapper: ReturnType<typeof mountFields>) =>
  wrapper.findAll('button').find((b) => b.text().startsWith('More filters'))!

describe('FilterFields', () => {
  it('rests with colour, rarity, type and price out and the rest folded', async () => {
    const wrapper = mountFields('c:r usd>=5')
    expect(more(wrapper).attributes('aria-expanded')).toBe('false')
    expect(more(wrapper).text()).toBe('More filters')
    await more(wrapper).trigger('click')
    expect(more(wrapper).attributes('aria-expanded')).toBe('true')
  })

  it('opens the fold, counted, when the query already uses something in it', () => {
    const wrapper = mountFields('c:r mv>=2 a:"John Avon"')
    expect(more(wrapper).attributes('aria-expanded')).toBe('true')
    expect(more(wrapper).text()).toContain('2 active')
  })

  it('reads and writes its fields through the query, leaving free text alone', async () => {
    const wrapper = mountFields('dragon o:flying')
    const text = wrapper.get<HTMLInputElement>('input[placeholder="e.g. draw a card"]')
    expect(text.element.value).toBe('flying')
    await text.setValue('draw a card')
    expect(query(wrapper)).toBe('dragon o:"draw a card"')
    await wrapper.get('[aria-label="Blue"]').trigger('click')
    expect(query(wrapper)).toContain('c:u')
    await wrapper.get('[aria-label="Foil"]').trigger('click')
    expect(query(wrapper)).toContain('is:foil')
  })

  it('writes a range from its two number fields', async () => {
    const wrapper = mountFields()
    const min = wrapper.get<HTMLInputElement>('[aria-label="Minimum USD price"]')
    await min.setValue('5')
    await min.trigger('change')
    await min.trigger('blur')
    expect(query(wrapper)).toBe('usd>=5')
  })

  it('offers "and higher" only with a rarity', async () => {
    const wrapper = mountFields()
    const up = () => wrapper.get('[aria-label="This rarity and higher"]')
    expect(up().attributes('disabled')).toBeDefined()
    await wrapper.setProps({ modelValue: 'r:rare' })
    await up().trigger('click')
    expect(query(wrapper)).toBe('r>=rare')
  })

  it('clears its own filters and nothing else', async () => {
    const wrapper = mountFields('dragon c:r mv>=2')
    await wrapper
      .findAll('button')
      .find((b) => b.text() === 'Clear')!
      .trigger('click')
    expect(query(wrapper)).toBe('dragon')
  })
})
