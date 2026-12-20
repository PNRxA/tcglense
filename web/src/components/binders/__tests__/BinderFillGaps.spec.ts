import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import type { BinderDetail } from '@/lib/api'
import BinderFillGaps from '../BinderFillGaps.vue'

// The "Fill N gaps" callout: shown only when the server's dry run counts a fillable gap on a
// linked binder, it names N of M and opens the confirmation.

function detail(over: Partial<BinderDetail['summary']> = {}, linked = true): BinderDetail {
  return {
    id: 4,
    game: 'mtg',
    name: 'Set',
    description: null,
    color: '#64748b',
    rows: 3,
    cols: 3,
    linked,
    is_public: false,
    handle: null,
    summary: {
      card_count: 2,
      value_usd: null,
      unpriced_count: 0,
      missing_count: 0,
      reserved_count: 11,
      fillable_count: 3,
      ...over,
    },
    slots: [],
    reserved: [],
    created_at: '2024-01-01T00:00:00Z',
    updated_at: '2024-01-01T00:00:00Z',
  }
}

const render = (binder: BinderDetail) =>
  mount(BinderFillGaps, { props: { binder }, global: { stubs: { teleport: true } } })

describe('BinderFillGaps', () => {
  it('says how many reserved slots the collection can fill and offers the fill', async () => {
    const wrapper = render(detail())
    const callout = wrapper.get('[data-testid="binder-fill-gaps"]')
    expect(callout.text()).toContain('3 of your 11 reserved slots can be filled')
    const button = callout.get('button')
    expect(button.text()).toBe('Fill 3 gaps')
    await button.trigger('click')
    expect(wrapper.emitted('update:open')).toEqual([[true]])
  })

  it('renders nothing when no gap is fillable, a standalone binder or a public read', () => {
    for (const binder of [
      detail({ fillable_count: 0 }),
      detail({ fillable_count: null, reserved_count: null }),
      detail({}, false),
    ]) {
      expect(render(binder).find('[data-testid="binder-fill-gaps"]').exists()).toBe(false)
    }
  })

  it('words a single gap in the singular', () => {
    const wrapper = render(detail({ fillable_count: 1, reserved_count: 1 }))
    expect(wrapper.text()).toContain('1 of your 1 reserved slot can be filled')
    expect(wrapper.get('button').text()).toBe('Fill 1 gap')
  })
})
