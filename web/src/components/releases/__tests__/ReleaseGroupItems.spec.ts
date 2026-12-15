import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent } from 'vue'
import { enableAutoUnmount, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import ReleaseGroupItems from '@/components/releases/ReleaseGroupItems.vue'
import type { Product, SecretLairDropRelease, SecretLairSale } from '@/lib/api'
import type { CalendarEntry } from '@/lib/releases'

// Which rows are expanded lives here, by entry key, because a started sale regroups its drops
// out of their `SaleGroup` into lone rows — remounting each `ReleaseEntry`. A row the reader
// opened must survive that.
enableAutoUnmount(afterEach)

const Stub = defineComponent({ template: '<div />' })
const router = createRouter({
  history: createMemoryHistory(),
  routes: [{ path: '/:any(.*)*', component: Stub }],
})

const SALE: SecretLairSale = {
  queue_opens_at: '2026-12-07T16:00:00Z',
  starts_at: '2026-12-07T17:00:00Z',
}
const SALE_GROUP = '[role="group"][aria-label^="Secret Lair sale"]'

function dropEntry(slug: string): CalendarEntry {
  const release: SecretLairDropRelease = {
    slug,
    title: `Drop ${slug}`,
    set_code: 'sld',
    released_at: '2026-12-07',
    products: [
      { id: `${slug}-1`, name: `${slug} Foil Edition`, product_type: 'bundle' } as Product,
    ],
    sale: SALE,
    sale_time_unknown: false,
  }
  return { kind: 'drop', key: `drop:${slug}`, date: '2026-12-07', release }
}

describe('ReleaseGroupItems', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    vi.setSystemTime(new Date('2026-12-07T16:30:00Z'))
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('keeps an expanded row open when its sale group dissolves', async () => {
    const wrapper = mount(ReleaseGroupItems, {
      props: {
        game: 'mtg',
        entries: [dropEntry('alpha'), dropEntry('beta')],
        tenseAt: Date.now(),
      },
      global: { plugins: [router] },
    })
    const row = (slug: string) =>
      wrapper.findAll('article').find((a) => a.text().includes(`Drop ${slug}`))!
    const toggle = (slug: string) => row(slug).get('button[aria-expanded]')

    // Both drops share one still-ahead sale: one group, both rows collapsed.
    expect(wrapper.findAll(SALE_GROUP)).toHaveLength(1)
    expect(wrapper.get(SALE_GROUP).findAll('article')).toHaveLength(2)
    await toggle('alpha').trigger('click')
    expect(toggle('alpha').attributes('aria-expanded')).toBe('true')

    // The sale starts: the group dissolves and the rows remount as lone entries.
    await wrapper.setProps({ tenseAt: Date.parse('2026-12-07T17:00:00Z') })
    expect(wrapper.find(SALE_GROUP).exists()).toBe(false)
    expect(wrapper.findAll('article')).toHaveLength(2)

    expect(toggle('alpha').attributes('aria-expanded')).toBe('true')
    expect(row('alpha').find('a[href="/sealed/mtg/alpha-1"]').exists()).toBe(true)
    // The row nobody opened stays shut.
    expect(toggle('beta').attributes('aria-expanded')).toBe('false')
    expect(row('beta').find('a[href="/sealed/mtg/beta-1"]').exists()).toBe(false)

    // And it still toggles as a lone row.
    await toggle('alpha').trigger('click')
    expect(toggle('alpha').attributes('aria-expanded')).toBe('false')
    expect(row('alpha').find('a[href="/sealed/mtg/alpha-1"]').exists()).toBe(false)
  })
})
