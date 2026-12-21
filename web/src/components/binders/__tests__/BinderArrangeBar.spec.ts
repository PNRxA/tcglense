import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import BinderArrangeBar from '../BinderArrangeBar.vue'

// Rearrange mode's toolbar: what is selected, the actions gated on a selection (and "Close
// empty pockets" on there being one to close), and the target-picking prompt with its cancel.

function render(props: Record<string, unknown> = {}) {
  return mount(BinderArrangeBar, {
    props: {
      summary: { cards: 0, gaps: 0, empty: 0 },
      picking: false,
      busy: false,
      emptyCount: 0,
      ...props,
    },
  })
}

function button(wrapper: ReturnType<typeof render>, name: string) {
  const found = wrapper.findAll('button').find((b) => b.text().includes(name))
  if (!found) throw new Error(`no button "${name}"`)
  return found
}

describe('BinderArrangeBar', () => {
  it('with nothing selected, only page selection, compaction and Done are offered', () => {
    const wrapper = render()
    expect(wrapper.text()).toContain('0 selected')
    expect(wrapper.text()).toContain('Shift-click')
    for (const name of ['Move…', 'Remove', 'Remove & close up', 'Clear selection']) {
      expect(button(wrapper, name).attributes('disabled')).toBeDefined()
    }
    expect(button(wrapper, 'Select page').attributes('disabled')).toBeUndefined()
    expect(button(wrapper, 'Close empty pockets').attributes('disabled')).toBeDefined()
  })

  it('says what is selected and emits each action', async () => {
    const wrapper = render({ summary: { cards: 2, gaps: 1, empty: 0 }, emptyCount: 4 })
    expect(wrapper.text()).toContain('3 selected')
    expect(wrapper.text()).toContain('2 cards and 1 gap')
    const actions: [string, string][] = [
      ['Select page', 'selectPage'],
      ['Move…', 'move'],
      ['Remove & close up', 'removeCloseUp'],
      ['Clear selection', 'clear'],
      ['Close empty pockets', 'compact'],
      ['Done', 'done'],
    ]
    for (const [name, event] of actions) {
      await button(wrapper, name).trigger('click')
      expect(wrapper.emitted(event)).toHaveLength(1)
    }
    await wrapper
      .findAll('button')
      .find((b) => b.text() === 'Remove')!
      .trigger('click')
    expect(wrapper.emitted('remove')).toHaveLength(1)
  })

  it('while a landing spot is picked, prompts and cancels', async () => {
    const wrapper = render({ summary: { cards: 2, gaps: 0, empty: 1 }, picking: true })
    expect(wrapper.text()).toContain('first of the 3 selected')
    expect(wrapper.text()).not.toContain('Select page')
    await button(wrapper, 'Cancel').trigger('click')
    expect(wrapper.emitted('cancelPick')).toHaveLength(1)
  })
})
