import { describe, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import { makeBuildablePrecon } from '@/test/fixtures'

vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({
    formatUsd: (raw: string | null | undefined) => (raw == null ? null : `$${raw}`),
  }),
}))

import PreconBuildableLine from '../PreconBuildableLine.vue'
import PreconTile from '../PreconTile.vue'

describe('PreconBuildableLine (issue #762)', () => {
  it('shows how much is held, what is left and what it costs', () => {
    const wrapper = mount(PreconBuildableLine, { props: { row: makeBuildablePrecon('a') } })
    expect(wrapper.text()).toContain('82% · 12 cards + 18 basic lands to go')
    expect(wrapper.text()).toContain('$41.20 to finish')
    // The meter is the same floored share as the label.
    expect(wrapper.find('[style]').attributes('style')).toContain('width: 82%')
  })

  it('draws an exact share at its own width, like the label (0.58 * 100 is 57.99…)', () => {
    const row = makeBuildablePrecon('a', { share: 0.58 })
    const wrapper = mount(PreconBuildableLine, { props: { row } })
    expect(wrapper.text()).toContain('58% ·')
    expect(wrapper.find('[style]').attributes('style')).toContain('width: 58%')
  })

  it('marks a cost with an unpriced card behind it as a floor', () => {
    const row = makeBuildablePrecon('a', { missing_unpriced_cards: 1 })
    const wrapper = mount(PreconBuildableLine, { props: { row } })
    expect(wrapper.text()).toContain('at least $41.20 to finish')
  })

  it('says the missing cards are unpriced — never $0, never blank — when none is priced', () => {
    const row = makeBuildablePrecon('a', { missing_cheapest_usd: null, missing_unpriced_cards: 4 })
    const wrapper = mount(PreconBuildableLine, { props: { row } })
    expect(wrapper.text()).not.toContain('$')
    expect(wrapper.text()).not.toContain('to finish')
    expect(wrapper.text()).toContain('no prices for the missing cards')
  })

  it('says a complete deck is complete, with no meter or cost', () => {
    const row = makeBuildablePrecon('a', {
      owned: 100,
      missing_count: 0,
      missing_cards: 0,
      nonbasic_owned: 70,
      nonbasic_missing_count: 0,
      share: 1,
      missing_cheapest_usd: null,
    })
    const wrapper = mount(PreconBuildableLine, { props: { row } })
    expect(wrapper.text()).toContain('Complete · you own every card')
    expect(wrapper.find('[style]').exists()).toBe(false)
  })
})

describe('PreconTile', () => {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: defineComponent({ template: '<div />' }) }],
  })

  it('carries a per-reader line in its slot, under the public facts', () => {
    const row = makeBuildablePrecon('eldrazi-unbound')
    const wrapper = mount(PreconTile, {
      props: { precon: row.precon, game: 'mtg' },
      slots: { default: '<p data-testid="extra">held</p>' },
      global: { plugins: [router], stubs: { CardImage: true, ManaSymbols: true } },
    })
    expect(wrapper.find('[data-testid="extra"]').exists()).toBe(true)
    expect(wrapper.text()).toContain('Eldrazi Unbound')
  })

  it('draws nothing extra without one — the public browse is unchanged', () => {
    const row = makeBuildablePrecon('eldrazi-unbound')
    const wrapper = mount(PreconTile, {
      props: { precon: row.precon, game: 'mtg' },
      global: { plugins: [router], stubs: { CardImage: true, ManaSymbols: true } },
    })
    expect(wrapper.find('[data-testid="precon-buildable"]').exists()).toBe(false)
  })
})
