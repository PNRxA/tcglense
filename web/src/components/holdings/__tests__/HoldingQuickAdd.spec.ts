import { afterEach, describe, expect, it } from 'vitest'
import { DOMWrapper, enableAutoUnmount, mount } from '@vue/test-utils'
import QuickAddBox from '@/components/collection/QuickAddBox.vue'
import HoldingQuickAdd from '../HoldingQuickAdd.vue'

enableAutoUnmount(afterEach)

describe('HoldingQuickAdd', () => {
  it('adds cards by default and sealed products once picked, to the same list', async () => {
    const wrapper = mount(HoldingQuickAdd, {
      props: { game: 'mtg', list: 'wishlist' },
      global: { stubs: { QuickAddBox: true } },
      attachTo: document.body,
    })
    const box = () => wrapper.getComponent(QuickAddBox).props()
    expect(box()).toMatchObject({ kind: 'card', list: 'wishlist', game: 'mtg' })

    await wrapper.get('button').trigger('click')
    const sealed = [...document.querySelectorAll('[role="menuitemradio"]')].find(
      (item) => item.textContent?.trim() === 'Sealed product',
    )!
    await new DOMWrapper(sealed).trigger('click')
    expect(box()).toMatchObject({ kind: 'product', list: 'wishlist' })
    expect(wrapper.get('button').attributes('aria-label')).toContain('Sealed product')
  })
})
