import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import BinderMoveBanner from '../BinderMoveBanner.vue'

// The single-pocket picking banner: Swap | Insert for a move (two-way bound, the prompt
// following the mode), the shift prompt with no toggle, and a cancel.

describe('BinderMoveBanner', () => {
  it('switches a move between swap and insert, explaining each', async () => {
    const wrapper = mount(BinderMoveBanner, {
      props: {
        kind: 'move' as const,
        mode: 'swap' as const,
        'onUpdate:mode': (m: unknown) => wrapper.setProps({ mode: m as 'swap' }),
      },
    })
    expect(wrapper.text()).toContain('a filled one swaps')
    const insert = wrapper.findAll('button').find((b) => b.text() === 'Insert')!
    await insert.trigger('click')
    expect(wrapper.emitted('update:mode')).toEqual([['insert']])
    expect(wrapper.text()).toContain('shift along by one')
  })

  it('a shift has no mode toggle; Cancel cancels', async () => {
    const wrapper = mount(BinderMoveBanner, { props: { kind: 'shift' } })
    expect(wrapper.text()).toContain('everything after it move together')
    expect(wrapper.findAll('button').some((b) => b.text() === 'Insert')).toBe(false)
    await wrapper
      .findAll('button')
      .find((b) => b.text().includes('Cancel'))!
      .trigger('click')
    expect(wrapper.emitted('cancel')).toHaveLength(1)
  })
})
