import { afterEach, describe, expect, it } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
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
    cover_slots: 0,
    linked,
    is_public: false,
    handle: null,
    summary: {
      card_count: 2,
      value_usd: null,
      unpriced_count: 0,
      missing_count: 0,
      reserved_count: 11,
      reserved_value_usd: null,
      reserved_unpriced_count: 11,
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

// The confirmation dialog, rendered for real (teleported into the body).
let opened: VueWrapper | undefined

async function renderOpen(binder: BinderDetail) {
  opened = mount(BinderFillGaps, { props: { binder, open: true }, attachTo: document.body })
  await flushPromises()
  return opened
}

const dialog = () => document.body.querySelector<HTMLElement>('[role="dialog"]')!
const dialogText = () => dialog().textContent?.replace(/\s+/g, ' ') ?? ''

afterEach(() => {
  opened?.unmount()
  opened = undefined
  document.body.innerHTML = ''
})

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
    expect(wrapper.text()).toContain("it's marked In collection")
    expect(wrapper.get('button').text()).toBe('Fill 1 gap')
  })

  it('says "they\'re marked" for several fillable gaps', () => {
    expect(render(detail()).text()).toContain("they're marked In collection")
  })

  it('confirms what the fill does, naming the gaps that stay reserved', async () => {
    const wrapper = await renderOpen(detail())
    expect(dialogText()).toContain('Fill 3 gaps from your collection?')
    expect(dialogText()).toContain(
      "Places 3 cards you already own — and that aren't already in one of your linked binders",
    )
    expect(dialogText()).toContain('The other 8 gaps stay reserved.')
    const fill = [...dialog().querySelectorAll('button')].find(
      (b) => b.textContent?.trim() === 'Fill 3 gaps',
    )
    fill!.click()
    expect(wrapper.emitted('confirm')).toEqual([[]])
  })

  it('words a single gap left reserved in the singular', async () => {
    await renderOpen(detail({ fillable_count: 3, reserved_count: 4 }))
    expect(dialogText()).toContain('The other 1 gap stays reserved.')
  })

  it('keeps the dialog worded as it opened while a finished fill updates the count', async () => {
    const wrapper = await renderOpen(detail())
    await wrapper.setProps({ binder: detail({ fillable_count: 0, reserved_count: 8 }) })
    expect(dialogText()).toContain('Fill 3 gaps from your collection?')
    expect(dialogText()).not.toContain('0 gaps')
  })
})
