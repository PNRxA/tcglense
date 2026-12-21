import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { mount } from '@vue/test-utils'
import type { SlipCatalog } from '@/lib/api'

// `/printers`' tabletop slips: one tile per helper the server lists plus "Custom token…", each
// opening the slip dialog for that choice; a failed catalog is one muted line.

const catalog = {
  data: ref<SlipCatalog | undefined>(undefined),
  isPending: ref(true),
  isError: ref(false),
}
vi.mock('@/composables/printerQueries', () => ({ useSlipCatalogQuery: () => catalog }))

// The dialog stub shows what it was opened for.
const DialogStub = defineComponent({
  props: { open: Boolean, choice: { type: Object, default: null }, limits: Object },
  setup(props) {
    return () =>
      h('div', { 'data-test': 'dialog' }, [
        props.open ? 'open' : 'closed',
        ` ${JSON.stringify(props.choice)} ${JSON.stringify(props.limits)}`,
      ])
  },
})

const { default: SlipPicker } = await import('@/components/printers/SlipPicker.vue')

const CATALOG: SlipCatalog = {
  helpers: [
    { id: 'monarch', name: 'The Monarch', summary: 'Draw a card at your end step.' },
    { id: 'ring', name: 'The Ring Tempts You', summary: 'Your Ring-bearer grows.' },
  ],
  custom: { name_max: 60, type_line_max: 60, text_max: 500, pt_max: 4 },
}

function mountPicker() {
  return mount(SlipPicker, {
    global: { stubs: { PrintSlipDialog: DialogStub } },
  })
}

beforeEach(() => {
  catalog.data.value = undefined
  catalog.isPending.value = true
  catalog.isError.value = false
})

describe('SlipPicker', () => {
  it('shows skeletons while loading', () => {
    const wrapper = mountPicker()
    expect(wrapper.findAll('button')).toHaveLength(0)
    expect(wrapper.find('[data-slot="skeleton"]').exists()).toBe(true)
  })

  it('lists every helper plus the custom token, and opens the dialog for the one clicked', async () => {
    catalog.data.value = CATALOG
    catalog.isPending.value = false
    const wrapper = mountPicker()
    const buttons = wrapper.findAll('button')
    expect(buttons.map((b) => b.text())).toEqual([
      expect.stringContaining('The Monarch'),
      expect.stringContaining('The Ring Tempts You'),
      expect.stringContaining('Custom token'),
    ])
    expect(buttons[0]!.text()).toContain('Draw a card at your end step.')

    await buttons[1]!.trigger('click')
    const dialog = wrapper.get('[data-test="dialog"]').text()
    expect(dialog).toContain('open')
    expect(dialog).toContain('"id":"ring"')
    expect(dialog).toContain('"pt_max":4')

    await buttons[2]!.trigger('click')
    expect(wrapper.get('[data-test="dialog"]').text()).toContain('{"kind":"custom"}')
  })

  it('says so when the catalog failed, without tiles', () => {
    catalog.isPending.value = false
    catalog.isError.value = true
    const wrapper = mountPicker()
    expect(wrapper.text()).toContain("Couldn't load the tabletop slips")
    expect(wrapper.findAll('button')).toHaveLength(0)
  })
})
