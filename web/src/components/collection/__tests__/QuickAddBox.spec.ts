import { describe, it, expect, vi } from 'vitest'
import { ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'

// Drive the box off controlled suggestions rather than the network: the composable is
// mocked so the test exercises the combobox's rendering / keyboard / selection logic,
// not the query layer (covered by the API path + backend tests). The whole module is
// replaced, so the print-picker's query hook is stubbed here too (the dialog itself is
// stubbed out below, so it never runs), and the product-suggestion hook (#364) is added.
const products = vi.hoisted(() => [
  {
    id: '100',
    name: 'Bloomburrow Play Booster Box',
    set_code: 'blb',
    set_name: 'Bloomburrow',
    product_type: 'play_display',
    url: null,
    has_image: true,
    prices: { usd: '99.99', usd_foil: null },
    msrp: null,
    released_at: null,
  },
  {
    id: '200',
    name: 'Bloomburrow Collector Booster Box',
    set_code: 'blb',
    set_name: 'Bloomburrow',
    product_type: 'collector_display',
    url: null,
    has_image: true,
    prices: { usd: '249.99', usd_foil: null },
    msrp: null,
    released_at: null,
  },
])

vi.mock('@/composables/useQuickAdd', () => ({
  QUICK_ADD_MIN_CHARS: 2,
  useCardNameSuggestions: () => ({
    data: ref({ data: ['Lightning Bolt', 'Lightning Helix'] }),
    isFetching: ref(false),
  }),
  useProductSuggestions: () => ({
    data: ref({ data: products }),
    isFetching: ref(false),
  }),
}))

import QuickAddBox from '../QuickAddBox.vue'

// Records the props the box hands the print picker, so we can assert which name was
// chosen, which list it targets, and that it opened — without mounting the real dialog
// (and its own queries).
const DialogStub = {
  name: 'QuickAddPrintDialog',
  props: ['open', 'game', 'name', 'list', 'reportSaved'],
  emits: ['update:open'],
  template: '<div class="dialog-stub" :data-open="String(open)">{{ name }}</div>',
}

// The sealed-product step-two dialog (#364), stubbed the same way.
const ProductDialogStub = {
  name: 'QuickAddProductDialog',
  props: ['open', 'game', 'product', 'list'],
  emits: ['update:open'],
  template: '<div class="product-dialog-stub" :data-open="String(open)">{{ product?.name }}</div>',
}

// The per-suggestion thumbnail (#462), stubbed so the test asserts which product each row
// renders an image for without pulling in the image-load internals.
const ProductImageStub = {
  name: 'ProductImage',
  props: ['game', 'id', 'name', 'hasImage', 'size'],
  template: '<div class="product-image-stub" :data-id="id" :data-size="size" />',
}

function mountBox(props: Record<string, unknown> = {}) {
  return mount(QuickAddBox, {
    props: { game: 'mtg', ...props },
    global: {
      stubs: {
        QuickAddPrintDialog: DialogStub,
        QuickAddProductDialog: ProductDialogStub,
        ProductImage: ProductImageStub,
      },
    },
  })
}

describe('QuickAddBox', () => {
  it('shows the matching names as options once the term is long enough', async () => {
    const wrapper = mountBox()
    // Below the minimum: no dropdown.
    await wrapper.find('input').setValue('l')
    await flushPromises()
    expect(wrapper.find('[role="listbox"]').exists()).toBe(false)

    await wrapper.find('input').setValue('li')
    await flushPromises()
    const options = wrapper.findAll('[role="option"]')
    expect(options.map((o) => o.text())).toEqual(['Lightning Bolt', 'Lightning Helix'])
    // Options are navigated via arrow keys + aria-activedescendant, so they stay out of
    // the tab order (the input is the single tab stop).
    expect(options.every((o) => o.attributes('tabindex') === '-1')).toBe(true)
    // Card-name suggestions have no single representative art, so no thumbnail (#462).
    expect(wrapper.find('.product-image-stub').exists()).toBe(false)
    wrapper.unmount()
  })

  it('relays the print picker\u2019s landed write to the host page', async () => {
    // The scan page binds `@saved` here to file a card added by name in the same session
    // history a scanned card lands in. Nothing else listens, so only this pins the hop.
    const wrapper = mountBox()
    await wrapper.find('input').setValue('li')
    await flushPromises()
    await wrapper.findAll('[role="option"]')[0]!.trigger('click')
    await flushPromises()

    const write = {
      id: 'bolt-1',
      quantity: 1,
      foil_quantity: 0,
      previous: { quantity: 0, foil_quantity: 0 },
      card: { id: 'bolt-1', name: 'Lightning Bolt' },
    }
    // The box outlives the dialog, so this last hop is a normal event; the dialog receives
    // the reporter as a callback prop because a tile's save can land after it unmounts.
    const report = wrapper.findComponent(DialogStub).props('reportSaved') as (w: unknown) => void
    report(write)
    expect(wrapper.emitted('saved')).toEqual([[write]])
    wrapper.unmount()
  })

  it('reports a write that lands after the box unmounted, with the list it went to', async () => {
    // The scan page swaps the box on a destination change; a debounced save can land after
    // that, when an emit would be dropped. The callback prop still reaches the host.
    const reportSaved = vi.fn<(write: unknown, list: string) => void>()
    const wrapper = mountBox({ list: 'wishlist', reportSaved })
    await wrapper.find('input').setValue('li')
    await flushPromises()
    await wrapper.findAll('[role="option"]')[0]!.trigger('click')
    await flushPromises()
    const report = wrapper.findComponent(DialogStub).props('reportSaved') as (w: unknown) => void
    wrapper.unmount()

    const write = { id: 'bolt-1', quantity: 1, foil_quantity: 0 }
    report(write)
    expect(reportSaved).toHaveBeenCalledExactlyOnceWith(write, 'wishlist')
  })

  it('keeps the typed term when the host refuses a pick, and clears it on a yes', async () => {
    const acceptPick = vi.fn<(name: string) => Promise<boolean>>().mockResolvedValueOnce(false)
    const wrapper = mountBox({ pickOnly: true, acceptPick })
    const input = () => wrapper.find('input').element as HTMLInputElement
    await wrapper.find('input').setValue('li')
    await flushPromises()
    await wrapper.findAll('[role="option"]')[0]!.trigger('click')
    await flushPromises()
    expect(acceptPick).toHaveBeenCalledExactlyOnceWith('Lightning Bolt')
    expect(input().value).toBe('li')
    expect(wrapper.findComponent(DialogStub).exists()).toBe(false)

    acceptPick.mockResolvedValueOnce(true)
    await wrapper.find('input').trigger('focus')
    await flushPromises()
    await wrapper.findAll('[role="option"]')[1]!.trigger('click')
    await flushPromises()
    expect(acceptPick).toHaveBeenLastCalledWith('Lightning Helix')
    expect(input().value).toBe('')
    wrapper.unmount()
  })

  it('opens the print picker for the clicked name', async () => {
    const wrapper = mountBox()
    await wrapper.find('input').setValue('li')
    await flushPromises()

    await wrapper.findAll('[role="option"]')[1]!.trigger('click')
    await flushPromises()

    const dialog = wrapper.findComponent(DialogStub)
    expect(dialog.props('open')).toBe(true)
    expect(dialog.props('name')).toBe('Lightning Helix')
    // The box resets so the next quick-add starts fresh.
    expect((wrapper.find('input').element as HTMLInputElement).value).toBe('')
    wrapper.unmount()
  })

  it('lets the keyboard highlight and choose a name', async () => {
    const wrapper = mountBox()
    const input = wrapper.find('input')
    await input.setValue('li')
    await flushPromises()

    await input.trigger('keydown', { key: 'ArrowDown' }) // highlight first
    await input.trigger('keydown', { key: 'ArrowDown' }) // highlight second
    await input.trigger('keydown', { key: 'Enter' })
    await flushPromises()

    const dialog = wrapper.findComponent(DialogStub)
    expect(dialog.props('open')).toBe(true)
    expect(dialog.props('name')).toBe('Lightning Helix')
    wrapper.unmount()
  })

  it('labels the box for the wish list and targets the print picker at it (#167)', async () => {
    const wrapper = mountBox({ list: 'wishlist' })
    expect(wrapper.find('input').attributes('aria-label')).toBe(
      'Quick add a card to your wish list',
    )

    await wrapper.find('input').setValue('li')
    await flushPromises()
    await wrapper.findAll('[role="option"]')[0]!.trigger('click')
    await flushPromises()

    expect(wrapper.findComponent(DialogStub).props('list')).toBe('wishlist')
    wrapper.unmount()
  })

  it('suggests sealed products and opens the product dialog in kind="product" (#364)', async () => {
    const wrapper = mountBox({ kind: 'product' })
    expect(wrapper.find('input').attributes('aria-label')).toBe(
      'Quick add a sealed product to your collection',
    )

    await wrapper.find('input').setValue('bloom')
    await flushPromises()
    const options = wrapper.findAll('[role="option"]')
    expect(options).toHaveLength(2)
    // Each option shows the product name plus a set · type sublabel.
    expect(options[0]!.text()).toContain('Bloomburrow Play Booster Box')
    expect(options[0]!.text()).toContain('Bloomburrow')
    expect(options[0]!.text()).toContain('Play Booster Box')
    // …and a small thumbnail so the box is recognisable when its name truncates (#462).
    const thumbs = wrapper.findAll('.product-image-stub')
    expect(thumbs).toHaveLength(2)
    expect(thumbs.map((t) => t.attributes('data-id'))).toEqual(['100', '200'])
    expect(thumbs.every((t) => t.attributes('data-size') === 'small')).toBe(true)

    await options[1]!.trigger('click')
    await flushPromises()

    const productDialog = wrapper.findComponent(ProductDialogStub)
    expect(productDialog.props('open')).toBe(true)
    expect(productDialog.props('product')).toMatchObject({ id: '200' })
    expect(productDialog.props('list')).toBe('collection')
    // The card print picker never mounts in product mode.
    expect(wrapper.findComponent(DialogStub).exists()).toBe(false)
    // The box resets so the next quick-add starts fresh.
    expect((wrapper.find('input').element as HTMLInputElement).value).toBe('')
    wrapper.unmount()
  })
})
