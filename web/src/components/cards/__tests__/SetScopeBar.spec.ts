import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import SetScopeBar from '../SetScopeBar.vue'

function mountBar(props: Record<string, unknown> = {}) {
  return mount(SetScopeBar, {
    props: {
      includeRelated: false,
      isMainSet: true,
      mainName: 'Bloomburrow',
      relatedCount: 3,
      setsWord: 'sets',
      memberOptions: [],
      activeSetCode: 'blb',
      originName: 'Bloomburrow',
      ...props,
    },
  })
}

describe('SetScopeBar', () => {
  it('offers the related sets, and says what that folds in', async () => {
    const wrapper = mountBar()
    const button = wrapper.findAll('button')[0]!
    expect(button.text()).toBe('View with 3 related sets')
    expect(button.attributes('title')).toContain('tokens, promos, decks')
    await button.trigger('click')
    expect(wrapper.emitted('toggle')).toEqual([[true]])
  })

  it('goes back to the one set', async () => {
    const wrapper = mountBar({ includeRelated: true })
    const button = wrapper.findAll('button')[0]!
    expect(button.text()).toBe('View just this set')
    await button.trigger('click')
    expect(wrapper.emitted('toggle')).toEqual([[false]])
    expect(wrapper.find('[aria-label="Jump to a set in this group"]').exists()).toBe(true)
  })
})
