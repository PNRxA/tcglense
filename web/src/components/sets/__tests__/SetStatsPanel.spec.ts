import { describe, expect, it } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createRouter, createMemoryHistory } from 'vue-router'
import { createPinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { SetStats } from '@/lib/api'
import { fullStats } from '@/lib/__tests__/fixtures/setStats'
import SetStatsPanel from '../SetStatsPanel.vue'

async function mountOpen(stats: SetStats) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { template: '<div />' } }],
  })
  const queryClient = new QueryClient()
  // Seeded fresh, so opening the panel reads the cache and never fetches.
  queryClient.setQueryData(['set-stats', 'mtg', 'tst'], stats)
  const wrapper = mount(SetStatsPanel, {
    props: { game: 'mtg', code: 'tst' },
    global: { plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]] },
  })
  await wrapper.get('button[aria-expanded="false"]').trigger('click')
  await flushPromises()
  return wrapper
}

describe('SetStatsPanel', () => {
  it('rests collapsed and draws every section once opened', async () => {
    const wrapper = await mountOpen(fullStats)
    const text = wrapper.text()
    expect(text).toContain('10 printings · 8 distinct cards')
    for (const heading of [
      'Colour identity',
      'Rarity',
      'Mana curve',
      'Card types',
      'New cards vs reprints',
      'Top keywords',
      'Top artists',
      'Cost to complete',
    ]) {
      expect(text).toContain(heading)
    }
    expect(text).toContain('$40.00')
    // Footnotes only where they explain something: a land bucket, types summing past the cards.
    expect(text).toContain('Lands are counted apart')
    expect(text).not.toContain('two types counts in each')
    expect(text).toContain('70%')
    expect(text).toContain('1 printing without a price')
    // The keyword and artist links filter the set's own grid.
    const hrefs = wrapper.findAll('a').map((a) => a.attributes('href'))
    expect(hrefs).toContain('/cards/mtg/sets/tst?q=kw:%22Flying%22')
    expect(hrefs).toContain('/cards/mtg/sets/tst?q=a:%22Rebecca+Guay%22')
    expect(hrefs).toContain('/cards/mtg/cards/card-1')
  })

  it('hides the sections a set has nothing to say in', async () => {
    const wrapper = await mountOpen({
      ...fullStats,
      mana_curve: [],
      curve_cards: 0,
      average_mana_value: null,
      keywords: [],
      keyword_count: 0,
      reprints: null,
      cost: null,
    })
    const text = wrapper.text()
    expect(text).toContain('Colour identity')
    expect(text).toContain('Top artists')
    for (const hidden of [
      'Mana curve',
      'Top keywords',
      'New cards vs reprints',
      'Cost to complete',
    ]) {
      expect(text).not.toContain(hidden)
    }
  })

  it('drops the share line when too few printings are priced', async () => {
    const wrapper = await mountOpen({
      ...fullStats,
      cost: { ...fullStats.cost!, top_share: null },
    })
    expect(wrapper.text()).toContain('Cost to complete')
    expect(wrapper.text()).not.toContain('of the total')
  })

  it('says so for a set with no printings', async () => {
    const wrapper = await mountOpen({ ...fullStats, printings: 0, cards: 0 })
    expect(wrapper.text()).toContain('No cards in this set yet.')
    expect(wrapper.text()).not.toContain('Rarity')
  })
})
