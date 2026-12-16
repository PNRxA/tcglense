import { describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { ArtistStats } from '@/lib/api'
import ArtistStatsView from '../ArtistStatsView.vue'

const h = vi.hoisted(() => ({ withTags: true }))
vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>()
  return {
    ...actual,
    getArtistStats: () => Promise.resolve(stats(h.withTags)),
    listGames: () => Promise.resolve({ data: [{ id: 'mtg', name: 'Magic' }] }),
  }
})

function stats(withTags: boolean): ArtistStats {
  return {
    sort: 'printings',
    artists: {
      total_artists: 0,
      printings: 10,
      credited_printings: 0,
      multi_artist_printings: 0,
      illustrations: 8,
      limit: 100,
      rows: [],
    },
    art_tags: withTags ? { artworks: 8, tagged_artworks: 4, tags: 1, common: [], broad: [] } : null,
    signature_min_artworks: 10,
    signature_min_support: 3,
    signature_min_lift: 1.5,
  }
}

async function mountView(withTags: boolean) {
  h.withTags = withTags
  // A catch-all route only: the tag-browse page isn't routed on this branch, and the link
  // must render by path regardless.
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { template: '<div />' } }],
  })
  await router.push('/stats/mtg/artists')
  const wrapper = mount(ArtistStatsView, {
    props: { game: 'mtg' },
    global: {
      plugins: [
        router,
        createPinia(),
        [
          VueQueryPlugin,
          { queryClient: new QueryClient({ defaultOptions: { queries: { retry: false } } }) },
        ],
      ],
    },
  })
  await flushPromises()
  return wrapper
}

describe('ArtistStatsView', () => {
  it('links every art tag by path when the tag data is loaded', async () => {
    const wrapper = await mountView(true)
    const link = wrapper.findAll('a').find((a) => a.text() === 'View all art tags')
    expect(link?.attributes('href')).toBe('/stats/mtg/tags/art')
  })

  it('offers no tag-browse link, and no signature-tag sentence, without tag data', async () => {
    const wrapper = await mountView(false)
    expect(wrapper.text()).not.toContain('View all art tags')
    expect(wrapper.text()).not.toContain('Signature tags are')
    expect(wrapper.text()).toContain("Art tags aren't loaded yet.")
  })
})
