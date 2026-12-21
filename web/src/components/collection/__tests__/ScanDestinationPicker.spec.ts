import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import ScanDestinationPicker from '../ScanDestinationPicker.vue'
import type { Binder, BinderDetail, Deck, DeckDetail } from '@/lib/api'
import type { ScanDestinationKey } from '@/lib/scanDestination'
import { makeCard } from '@/test/fixtures'

const binders = [{ id: 3, name: 'Trade binder' }] as Binder[]
const decks = [{ id: 5, name: 'Elves' }] as Deck[]

function binderDetail(over: Partial<BinderDetail> = {}): BinderDetail {
  return { id: 3, name: 'Trade binder', linked: true, reserved: [], ...over } as BinderDetail
}

function mountPicker(
  destination: ScanDestinationKey,
  extra: { binder?: BinderDetail; deck?: DeckDetail; addToCollection?: boolean } = {},
) {
  return mount(ScanDestinationPicker, {
    props: {
      destination,
      binders,
      decks,
      binder: extra.binder,
      deck: extra.deck,
      deckSection: 'auto',
      addToCollection: extra.addToCollection ?? false,
    },
  })
}

const switches = (wrapper: ReturnType<typeof mountPicker>) => wrapper.findAll('[role="switch"]')

describe('ScanDestinationPicker', () => {
  it('names the current destination and offers no sub-options for the collection', () => {
    const wrapper = mountPicker({ kind: 'collection' })
    expect(wrapper.text()).toContain('Scanning into')
    expect(wrapper.text()).toContain('Collection')
    expect(switches(wrapper)).toHaveLength(0)
  })

  it('shows the binder by name, its gaps switch, and the linked collection switch (off)', async () => {
    const wrapper = mountPicker(
      { kind: 'binder', binderId: 3, gapsOnly: false },
      {
        binder: binderDetail({ reserved: [{ position: 1, card: makeCard('a'), fill_copy: null }] }),
      },
    )
    expect(wrapper.text()).toContain('Trade binder')
    expect(wrapper.text()).toContain('Only fill reserved gaps')
    expect(wrapper.text()).toContain('(1 open)')
    expect(wrapper.text()).toContain('Also add scanned cards to my collection')
    const [gaps, add] = switches(wrapper)
    expect(add!.attributes('aria-checked')).toBe('false')

    await gaps!.trigger('click')
    expect(wrapper.emitted('change')).toEqual([[{ kind: 'binder', binderId: 3, gapsOnly: true }]])

    await add!.trigger('click')
    expect(wrapper.emitted('update:addToCollection')).toEqual([[true]])
  })

  it('hides the collection switch for a standalone binder and the gaps switch without gaps', () => {
    const wrapper = mountPicker(
      { kind: 'binder', binderId: 3, gapsOnly: false },
      { binder: binderDetail({ linked: false }) },
    )
    expect(switches(wrapper)).toHaveLength(0)
  })

  it('keeps the gaps switch while gaps-only is on, so it can be turned back off', () => {
    const wrapper = mountPicker(
      { kind: 'binder', binderId: 3, gapsOnly: true },
      { binder: binderDetail({ linked: false }) },
    )
    expect(switches(wrapper)).toHaveLength(1)
    expect(switches(wrapper)[0]!.attributes('aria-checked')).toBe('true')
  })

  it('offers a section for a deck, automatic by default', () => {
    const deck = { id: 5, name: 'Elves', sections: [] } as unknown as DeckDetail
    const wrapper = mountPicker({ kind: 'deck', deckId: 5 }, { deck })
    expect(wrapper.text()).toContain('Elves')
    expect(wrapper.text()).toContain('Section')
    expect(wrapper.text()).toContain('Automatic (by card type)')
  })
})
