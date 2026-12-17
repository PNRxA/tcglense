import { describe, expect, it, vi } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { ArtistRow, ArtistStats } from '@/lib/api'
import { LEADERBOARD_PREVIEW, useArtistStats } from '@/composables/useArtistStats'
import ArtistLeaderboard from '../ArtistLeaderboard.vue'

// 24 artists — the seeded catalog's count — so the board runs four past its first page.
const TOTAL = 24

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>()
  return {
    ...actual,
    getArtistStats: (_game: string, sort: string) => Promise.resolve(stats(sort)),
  }
})

function artist(n: number): ArtistRow {
  return {
    name: `Artist ${String(n).padStart(2, '0')}`,
    printings: TOTAL + 1 - n,
    illustrations: TOTAL + 1 - n,
    first_year: 2000,
    last_year: 2024,
    top_artwork: null,
    tagged_artworks: null,
    signature_tags: null,
  }
}

function stats(sort: string): ArtistStats {
  const rows = Array.from({ length: TOTAL }, (_, i) => artist(i + 1))
  return {
    sort,
    artists: {
      total_artists: TOTAL,
      printings: 400,
      credited_printings: 400,
      multi_artist_printings: 0,
      illustrations: 400,
      limit: 100,
      rows,
    },
    art_tags: null,
    signature_min_artworks: 10,
    signature_min_support: 3,
    signature_min_lift: 1.5,
  } as ArtistStats
}

// The page's real engine wired to the board, as `ArtistStatsView` wires them.
const Host = defineComponent({
  setup() {
    const game = ref('mtg')
    const { sort, rows, hiddenRows, expanded, data } = useArtistStats(game)
    return () =>
      h(ArtistLeaderboard, {
        game: game.value,
        rows: rows.value,
        hiddenRows: hiddenRows.value,
        totalArtists: data.value?.artists.total_artists ?? 0,
        minArtworks: 10,
        tagsLoaded: false,
        sort: sort.value,
        'onUpdate:sort': (value: typeof sort.value) => (sort.value = value),
        expanded: expanded.value,
        'onUpdate:expanded': (value: boolean) => (expanded.value = value),
      })
  },
})

async function mountBoard() {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { template: '<div />' } }],
  })
  await router.push('/stats/mtg/artists')
  const wrapper = mount(Host, {
    global: {
      plugins: [
        router,
        [
          VueQueryPlugin,
          { queryClient: new QueryClient({ defaultOptions: { queries: { retry: false } } }) },
        ],
      ],
    },
  })
  await flushPromises()
  return { wrapper, router }
}

const names = (wrapper: Awaited<ReturnType<typeof mountBoard>>['wrapper']) =>
  wrapper.findAll('li').map((li) => li.text())

const toggle = (wrapper: Awaited<ReturnType<typeof mountBoard>>['wrapper']) =>
  wrapper.findAll('button').find((b) => /^Show (\d+ more|fewer)$/.test(b.text()))

describe('ArtistLeaderboard', () => {
  it('shows the first page, then the rest on "Show more", then folds back', async () => {
    const { wrapper } = await mountBoard()
    const hidden = TOTAL - LEADERBOARD_PREVIEW

    expect(wrapper.findAll('li')).toHaveLength(LEADERBOARD_PREVIEW)
    expect(wrapper.text()).toContain(
      `The top ${LEADERBOARD_PREVIEW} of ${TOTAL} artists (${TOTAL} with “Show more”).`,
    )
    expect(toggle(wrapper)?.text()).toBe(`Show ${hidden} more`)

    await toggle(wrapper)!.trigger('click')
    expect(wrapper.findAll('li')).toHaveLength(TOTAL)
    // The revealed rows follow on in rank order, after the first page's.
    expect(names(wrapper)[LEADERBOARD_PREVIEW]).toContain('Artist 21')
    expect(names(wrapper)[TOTAL - 1]).toContain('Artist 24')
    expect(wrapper.text()).toContain(`All ${TOTAL} artists, ranked.`)
    expect(toggle(wrapper)?.text()).toBe('Show fewer')

    await toggle(wrapper)!.trigger('click')
    expect(wrapper.findAll('li')).toHaveLength(LEADERBOARD_PREVIEW)
    expect(toggle(wrapper)?.text()).toBe(`Show ${hidden} more`)
  })

  it('folds back to the first page when the ordering changes', async () => {
    const { wrapper, router } = await mountBoard()
    await toggle(wrapper)!.trigger('click')
    expect(wrapper.findAll('li')).toHaveLength(TOTAL)

    const byArt = wrapper.findAll('button').find((b) => b.text() === 'Artworks')
    expect(byArt, 'the artworks ordering toggle').toBeTruthy()
    await byArt!.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query.sort).toBe('illustrations')
    expect(wrapper.findAll('li')).toHaveLength(LEADERBOARD_PREVIEW)
    expect(toggle(wrapper)?.text()).toBe(`Show ${TOTAL - LEADERBOARD_PREVIEW} more`)
  })

  it('offers no toggle when every row fits on the first page', async () => {
    const wrapper = mount(ArtistLeaderboard, {
      props: {
        game: 'mtg',
        rows: [artist(1), artist(2)],
        hiddenRows: 0,
        totalArtists: 2,
        minArtworks: 10,
        tagsLoaded: false,
        sort: 'printings',
        expanded: false,
      },
      global: {
        plugins: [
          createRouter({
            history: createMemoryHistory(),
            routes: [{ path: '/:pathMatch(.*)*', component: { template: '<div />' } }],
          }),
        ],
      },
    })
    expect(toggle(wrapper as never)).toBeUndefined()
    expect(wrapper.text()).toContain('All 2 artists, ranked.')
  })
})
