import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import { defineComponent } from 'vue'
import type { DeckRowContention } from '@/lib/sharedCards'
import DeckSharedMarker from '../DeckSharedMarker.vue'

const contention: DeckRowContention = {
  name: 'Sol Ring',
  owned: 1,
  required: 3,
  shortBy: 2,
  quantity: 1,
  others: [
    { id: 2, name: 'Elves', quantity: 1, card_ids: ['sol-b'] },
    { id: 3, name: 'Zombies', quantity: 1, card_ids: ['sol-a'] },
  ],
}

async function mountMarker(overlay = false) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: defineComponent({ template: '<div />' }) }],
  })
  await router.push('/decks/mtg/1')
  return mount(DeckSharedMarker, {
    props: { game: 'mtg', contention, overlay },
    global: { plugins: [router] },
  })
}

describe('DeckSharedMarker', () => {
  it('links to the shared-cards page and names the other decks and the shortfall', async () => {
    const wrapper = await mountMarker()
    const link = wrapper.get('a')
    expect(link.attributes('href')).toBe('/decks/mtg/shared')
    expect(link.text()).toBe('Shared')
    const label = link.attributes('aria-label')
    expect(label).toContain('Shared with Elves (1), Zombies (1).')
    expect(label).toContain('2 short')
    expect(link.attributes('title')).toBe(label)
  })

  it('takes the design tokens, tinted in a list and backed over art', async () => {
    const list = await mountMarker()
    expect(list.get('a').classes()).toEqual(
      expect.arrayContaining(['bg-warning/15', 'text-warning', 'border-warning/40']),
    )
    const tile = await mountMarker(true)
    expect(tile.get('a').classes()).toEqual(
      expect.arrayContaining(['bg-background/90', 'text-warning']),
    )
    expect(tile.get('a').classes().join(' ')).not.toMatch(/amber|yellow|orange/)
  })
})
