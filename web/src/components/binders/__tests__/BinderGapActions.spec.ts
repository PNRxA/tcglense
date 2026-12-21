import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, RouterLinkStub, type VueWrapper } from '@vue/test-utils'
import BinderGapActions from '../BinderGapActions.vue'

// The owner's gap actions: hidden without reserved gaps (a public read has none), the buy
// dialog wired to the binder's source with its fillable note, the wish-list add behind a
// confirmation that says what it does, and the scan link aimed at the binder's gaps.

vi.mock('@/components/wishlist/BuyListDialog.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'BuyListDialog',
      props: ['game', 'source', 'label', 'emptyText', 'cardsOnly'],
      setup(props, { slots }) {
        return () => h('div', { 'data-testid': 'buy-dialog' }, [props.label, slots.note?.()])
      },
    }),
  }
})

const source = { key: ['binder-gaps-buy-list', 'mtg', 4], load: async () => ({}) as never }

function props(over: Record<string, unknown> = {}) {
  return {
    game: 'mtg',
    linked: true,
    reserved: 10,
    fillable: 3,
    buySource: source,
    buyNote: 'The 3 gaps it can are left off.',
    buyEmpty: 'Nothing to buy.',
    scanGaps: { kind: 'binder' as const, binderId: 4, gapsOnly: true },
    pending: false,
    result: null,
    ...over,
  }
}

const stubs = { RouterLink: RouterLinkStub }
let wrapper: VueWrapper | undefined
afterEach(() => {
  wrapper?.unmount()
  wrapper = undefined
  document.body.innerHTML = ''
})

const dialogText = () =>
  document.body.querySelector('[role="dialog"]')?.textContent?.replace(/\s+/g, ' ') ?? ''

describe('BinderGapActions', () => {
  it('renders nothing without reserved gaps', () => {
    wrapper = mount(BinderGapActions, { props: props({ reserved: 0 }), global: { stubs } })
    expect(wrapper.find('[data-testid="binder-gap-actions"]').exists()).toBe(false)
  })

  it('offers buy, wish list and scan-to-fill, counting the gaps the collection can’t fill', () => {
    wrapper = mount(BinderGapActions, { props: props(), global: { stubs } })
    const row = wrapper.find('[data-testid="binder-gap-actions"]')
    expect(row.text()).toContain('7 gaps your collection can’t fill')
    const buy = wrapper.findComponent({ name: 'BuyListDialog' })
    expect(buy.props('source')).toEqual(source)
    expect(buy.props('label')).toBe('Buy gaps')
    expect(buy.text()).toContain('The 3 gaps it can are left off.')
    expect(row.text()).toContain('Add gaps to wish list')
    const scan = wrapper.findComponent(RouterLinkStub)
    expect(scan.props('to')).toEqual({ path: '/scan', query: { to: 'binder:4:gaps' } })
    expect(scan.text()).toContain('Scan to fill gaps')
  })

  it('words a standalone binder’s gaps without the collection', () => {
    wrapper = mount(BinderGapActions, {
      props: props({ linked: false, fillable: 0, buyNote: null }),
      global: { stubs },
    })
    expect(wrapper.text()).toContain('10 gaps waiting for a card')
    expect(wrapper.text()).not.toContain('collection')
  })

  it('asks before adding, then emits the add', async () => {
    wrapper = mount(BinderGapActions, {
      props: props({ open: true }),
      global: { stubs },
      attachTo: document.body,
    })
    await flushPromises()
    const text = dialogText()
    expect(text).toContain('Add this binder’s gaps to your wish list?')
    expect(text).toContain('no card is added twice')
    expect(text).toContain('The 3 gaps your collection can fill are left off.')
    const confirm = [...document.body.querySelectorAll('button')].find(
      (b) => b.textContent?.trim() === 'Add to wish list',
    )!
    confirm.click()
    expect(wrapper.emitted('addToWishlist')).toHaveLength(1)
  })

  it('shows the result with a link to the wish list', async () => {
    wrapper = mount(BinderGapActions, {
      props: props({ open: true, result: 'Added 7 cards to your wish list.' }),
      global: { stubs },
      attachTo: document.body,
    })
    await flushPromises()
    expect(dialogText()).toContain('Added 7 cards to your wish list.')
    const link = wrapper
      .findAllComponents(RouterLinkStub)
      .find((l) => l.props('to') === '/wishlist/mtg')
    expect(link?.text()).toContain('View wish list')
  })
})
