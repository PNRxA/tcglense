import { describe, expect, it } from 'vitest'

import { mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import DeckCardRow from '../DeckCardRow.vue'
import OwnedCountBadge from '@/components/cards/OwnedCountBadge.vue'
import type { Card, CardFace, DeckCardEntry } from '@/lib/api'

const FACE: CardFace = {
  name: null,
  mana_cost: null,
  type_line: null,
  oracle_text: null,
  power: null,
  toughness: null,
  loyalty: null,
}

const card: Card = {
  id: 'zada',
  name: 'Zada, Hedron Grinder',
  set_code: 'ogw',
  set_name: 'Oath of the Gatewatch',
  collector_number: '111',
  rarity: 'rare',
  lang: 'en',
  released_at: '2016-01-22',
  mana_cost: '{3}{R}',
  cmc: 4,
  type_line: 'Legendary Creature — Goblin Ally',
  oracle_text: null,
  power: '3',
  toughness: '3',
  loyalty: null,
  color_identity: ['R'],
  colors: ['R'],
  layout: 'normal',
  prices: { usd: null, usd_foil: null, usd_etched: null, eur: null, tix: null },
  has_image: false,
  drop_name: null,
  drop_slug: null,
  drop_noun: null,
  secret_lair_bonus: false,
  secret_lair_spend_incentive: false,
  faces: [],
  legalities: null,
}

const entry: DeckCardEntry = { card, section_id: 1, quantity: 1, foil_quantity: 1 }

// The row links to the card page and reads the display currency (a Pinia store that observes
// the conversion rates through vue-query), so the tree needs all three plugins.
function mountRow(control = '', rowEntry: DeckCardEntry = entry) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/cards/:game/cards/:id', component: { template: '<div />' } }],
  })
  const pinia = createPinia()
  setActivePinia(pinia)
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return mount(DeckCardRow, {
    props: { game: 'mtg', entry: rowEntry },
    slots: { control },
    global: {
      plugins: [router, pinia, [VueQueryPlugin, { queryClient }]],
      components: { OwnedCountBadge },
    },
  })
}

describe('DeckCardRow', () => {
  // The owner's control renders one chip per finish, so a card with foil copies carries two.
  // A fixed width there let those chips overflow the cell and paint over the card name: the
  // column reserves room for the pair, and reserves it as a floor rather than a cap.
  it('sizes the control column as a minimum, so a two-chip control cannot overflow it', () => {
    const wrapper = mountRow(
      '<OwnedCountBadge :quantity="1" :foil-quantity="1" kind="owned" :tooltip="false" />',
    )

    const badge = wrapper.findComponent(OwnedCountBadge)
    const cell = badge.element.parentElement as HTMLElement
    const classes = [...cell.classList]
    expect(classes).toContain('min-w-18')
    expect(classes.some((c) => /^(sm:)?w-\d/.test(c))).toBe(false)
    // One width for every breakpoint: a name may not start in a different place on a phone
    // depending on whether its row happens to carry a foil chip.
    expect(classes.some((c) => /^(sm|md|lg):min-w-/.test(c))).toBe(false)

    // Both chips live in that one cell — the width it reserves is for the pair, not one chip.
    const chips = badge
      .findAll('span')
      .filter((s) => /(total|foil)$/.test(s.attributes('aria-label') ?? ''))
    expect(chips.map((c) => c.attributes('aria-label'))).toEqual(['2 total', '1 foil'])
  })

  // A transforming card (a Saga that becomes a creature, an MDFC) carries no top-level
  // mana cost at all — Scryfall puts it on the faces — so reading `card.mana_cost` straight
  // left the column blank for every one of them in a deck.
  it('shows the front face’s cost for a card with no top-level mana cost', () => {
    const kyoshi: Card = {
      ...card,
      id: 'kyoshi',
      name: 'The Legend of Kyoshi // Avatar Kyoshi',
      layout: 'transform',
      mana_cost: null,
      type_line: 'Enchantment — Saga // Legendary Creature — Avatar',
      faces: [
        { ...FACE, name: 'The Legend of Kyoshi', mana_cost: '{4}{G}{G}' },
        { ...FACE, name: 'Avatar Kyoshi', mana_cost: '' },
      ],
    }
    const wrapper = mountRow('', { ...entry, card: kyoshi })

    const pips = wrapper.findAll('i.ms').map((i) => i.attributes('aria-label'))
    expect(pips).toEqual(['4 generic mana', 'Green mana', 'Green mana'])
  })

  // The other half of the guard the fix rewrote: a card with no cost on either side must
  // render no pips at all, not an empty symbol run.
  it('renders no mana column for a card with no cost on any face', () => {
    const abbey: Card = {
      ...card,
      id: 'westvale',
      name: 'Westvale Abbey // Ormendahl, Profane Prince',
      layout: 'transform',
      mana_cost: null,
      type_line: 'Land // Legendary Creature — Demon',
      faces: [
        { ...FACE, name: 'Westvale Abbey', mana_cost: '' },
        { ...FACE, name: 'Ormendahl, Profane Prince', mana_cost: '' },
      ],
    }
    const wrapper = mountRow('', { ...entry, card: abbey })

    expect(wrapper.findAll('i.ms')).toHaveLength(0)
  })

  it('says a card is leaving Standard, unless a breach has more to say', async () => {
    const wrapper = mountRow()
    expect(wrapper.text()).not.toContain('Leaving')
    await wrapper.setProps({ leavingStandard: true })
    expect(wrapper.text()).toContain('Leaving Standard')
    await wrapper.setProps({ legalityStatus: 'banned' })
    expect(wrapper.text()).toContain('Banned')
    expect(wrapper.text()).not.toContain('Leaving')
  })

  it('keeps the card name in its own column, linking to the card page', () => {
    const link = mountRow().find('a')
    expect(link.attributes('href')).toBe('/cards/mtg/cards/zada')
    expect(link.text()).toBe('Zada, Hedron Grinder')
  })
})
