import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import { ApiError, type CommanderIdentity, type CommanderLandscape } from '@/lib/api'
import CommanderStatsView from '../CommanderStatsView.vue'

const h = vi.hoisted(() => ({
  calls: [] as string[],
  respond: (() => undefined) as () => unknown,
}))
vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>()
  return {
    ...actual,
    getCommanderLandscape: (game: string) => {
      h.calls.push(game)
      return Promise.resolve().then(h.respond)
    },
    listGames: () => Promise.resolve({ data: [{ id: 'mtg', name: 'Magic' }] }),
  }
})

const COLOURS = ['W', 'U', 'B', 'R', 'G']
const ALL_IDENTITIES: string[][] = Array.from({ length: 32 }, (_, mask) =>
  COLOURS.filter((_, bit) => mask & (1 << bit)),
).sort((a, b) => a.length - b.length)

function identity(
  letters: string[],
  overrides: Partial<CommanderIdentity> = {},
): CommanderIdentity {
  return {
    identity: letters,
    count: 0,
    banned: 0,
    by_year: [0, 0, 0],
    undated: 0,
    popular: [],
    unranked: 0,
    ...overrides,
  }
}

function landscape(): CommanderLandscape {
  const special: Record<string, Partial<CommanderIdentity>> = {
    WU: {
      count: 4,
      by_year: [1, 0, 3],
      popular: [
        { card_id: 'c1', name: 'Azorius Archon', edhrec_rank: 15 },
        { card_id: 'c2', name: 'Second Archon', edhrec_rank: 90 },
      ],
      unranked: 2,
    },
    B: {
      count: 1,
      by_year: [0, 1, 0],
      banned: 1,
      popular: [{ card_id: 'c3', name: 'Lich', edhrec_rank: 7 }],
    },
  }
  return {
    commanders: {
      total: 5,
      banned: 1,
      not_legal: 2,
      unknown_legality: 0,
      years: [2019, 2020, 2021],
      undated: 0,
      ranked_available: true,
      popular_limit: 5,
      identities: ALL_IDENTITIES.map((letters) => identity(letters, special[letters.join('')])),
    },
    combos: {
      available: true,
      total: 3,
      commander_legal: 2,
      by_identity: ALL_IDENTITIES.map((letters) => ({
        identity: letters,
        count: letters.join('') === 'WU' ? 3 : 0,
      })),
      by_bracket: [
        { tag: 'R', count: 2 },
        { tag: null, count: 1 },
      ],
      top_cards: [
        { oracle_id: 'o1', name: 'Combo Piece', card_id: 'p1', combos: 3 },
        { oracle_id: 'o2', name: 'Uncatalogued Piece', card_id: null, combos: 1 },
      ],
      top_cards_limit: 25,
      source: 'Commander Spellbook',
      source_url: 'https://commanderspellbook.com',
    },
    game_changers: {
      available: true,
      total: 2,
      cards: [
        {
          card_id: 'g1',
          name: 'Mighty Avatar',
          identity: ['W', 'U', 'B', 'R', 'G'],
          can_lead: true,
        },
        { card_id: 'g2', name: 'Rhystic Relic', identity: ['U'], can_lead: false },
      ],
    },
  }
}

async function mountView() {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/stats/:game/commander', component: CommanderStatsView, props: true },
      { path: '/stats', component: { template: '<div />' } },
      { path: '/stats/:game', component: { template: '<div />' } },
      { path: '/cards/:game/cards/:id', component: { template: '<div />' } },
    ],
  })
  await router.push('/stats/mtg/commander')
  await router.isReady()
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(CommanderStatsView, {
    props: { game: 'mtg' },
    global: { plugins: [router, createPinia(), [VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return wrapper
}

beforeEach(() => {
  h.calls = []
  h.respond = landscape
})

describe('CommanderStatsView', () => {
  it('renders the counts, what was counted, and every section', async () => {
    const wrapper = await mountView()
    expect(h.calls).toEqual(['mtg'])
    const text = wrapper.text()
    // The stats sub-page heading: Statistics → game → page, the registry's title.
    expect(wrapper.find('h1').text()).toBe('Commander landscape')
    expect(wrapper.find('nav').text()).toContain('Statistics')
    expect(wrapper.find('nav').text()).toContain('Magic')
    expect(text).toContain('New in 2021')
    expect(text).toContain('+3')
    expect(text).toContain('Azorius')
    // Excluded cards are said out loud, never silently dropped.
    expect(wrapper.find('[data-testid="commander-counted"]').text()).toContain(
      'Not counted: 1 card banned in Commander; 2 not legal in it',
    )
    // All 32 identities are rows, zeros included.
    expect(wrapper.findAll('[data-testid^="identity-"]')).toHaveLength(32)
    expect(wrapper.find('[data-testid="identity-B"]').text()).toContain('+1 banned')
    // With nothing picked: each identity's top commander, best rank first.
    const popular = wrapper.find('[data-testid="popular-commanders"]')
    expect(popular.text()).toContain('Most popular commander in each identity')
    expect(popular.findAll('li').map((li) => li.text())).toEqual([
      expect.stringContaining('Lich'),
      expect.stringContaining('Azorius Archon'),
    ])
    expect(popular.text()).toContain("EDHREC's global popularity")
    // Combos and Game Changers.
    const combos = wrapper.find('[data-testid="combo-landscape"]')
    expect(combos.text()).toContain('3 combos')
    expect(combos.text()).toContain('Ruthless (R)')
    expect(combos.text()).toContain('Untagged')
    const top = combos.find('[data-testid="combo-top-cards"]')
    expect(top.findAll('a').map((a) => a.text())).toEqual(['Combo Piece'])
    expect(top.text()).toContain('Uncatalogued Piece')
    const changers = wrapper.find('[data-testid="game-changers"]')
    expect(changers.text()).toContain('2 cards')
    expect(changers.findAll('li')[0]!.text()).toContain('Commander')
    expect(changers.findAll('li')[1]!.text()).not.toContain('Commander')
  })

  it('points the growth chart and the popular list at a picked identity, and back', async () => {
    const wrapper = await mountView()
    const growth = () =>
      wrapper
        .findAll('[data-testid="growth-chart"] [role="img"]')
        .map((c) => c.attributes('aria-label'))
    expect(growth()).toEqual([
      '2019: 1 new commander',
      '2020: 1 new commander',
      '2021: 3 new commanders',
    ])
    await wrapper.find('[data-testid="identity-WU"]').trigger('click')
    expect(wrapper.find('[data-testid="identity-WU"]').attributes('aria-pressed')).toBe('true')
    expect(growth()).toEqual([
      '2019: 1 new commander',
      '2020: 0 new commanders',
      '2021: 3 new commanders',
    ])
    const popular = wrapper.find('[data-testid="popular-commanders"]')
    expect(popular.text()).toContain('Most popular Azorius commanders')
    expect(popular.findAll('li')).toHaveLength(2)
    expect(popular.text()).toContain('2 commanders here carry no rank')
    // Picking it again clears the pick.
    await wrapper.find('[data-testid="identity-WU"]').trigger('click')
    expect(wrapper.find('[data-testid="popular-commanders"]').text()).toContain(
      'Most popular commander in each identity',
    )
  })

  it('agrees the banned and undated notes with their counts', async () => {
    h.respond = () => {
      const data = landscape()
      data.commanders.undated = 1
      const wu = data.commanders.identities.find((i) => i.identity.join('') === 'WU')!
      wu.undated = 2
      return data
    }
    const wrapper = await mountView()
    expect(wrapper.find('[data-testid="identity-B"] [title^="Also"]').attributes('title')).toBe(
      'Also 1 card that could lead but is banned in Commander',
    )
    expect(wrapper.find('[data-testid="undated"]').text()).toBe(
      "1 commander with no known printing date isn't charted.",
    )
    await wrapper.find('[data-testid="identity-WU"]').trigger('click')
    expect(wrapper.find('[data-testid="undated"]').text()).toBe(
      "2 commanders with no known printing date aren't charted.",
    )
  })

  it('brings the growth chart into view after a pick on a narrow layout only', async () => {
    const scroll = vi.fn<(arg?: boolean | ScrollIntoViewOptions) => void>()
    Element.prototype.scrollIntoView = scroll
    for (const narrow of [true, false]) {
      scroll.mockClear()
      window.matchMedia = ((query: string) => ({
        matches: query.includes('max-width') ? narrow : false,
      })) as unknown as typeof window.matchMedia
      const wrapper = await mountView()
      await wrapper.find('[data-testid="identity-WU"]').trigger('click')
      await flushPromises()
      expect(scroll).toHaveBeenCalledTimes(narrow ? 1 : 0)
      // Clearing the pick never scrolls.
      await wrapper.find('[data-testid="identity-WU"]').trigger('click')
      await flushPromises()
      expect(scroll).toHaveBeenCalledTimes(narrow ? 1 : 0)
    }
  })

  it('says a dataset is not loaded instead of drawing zeros', async () => {
    h.respond = () => {
      const data = landscape()
      data.commanders.ranked_available = false
      data.combos = { ...data.combos, available: false, total: 0, top_cards: [], by_bracket: [] }
      data.game_changers = { available: false, total: 0, cards: [] }
      return data
    }
    const wrapper = await mountView()
    expect(wrapper.find('[data-testid="popular-commanders"]').text()).toContain(
      "EDHREC popularity ranks aren't loaded",
    )
    const combos = wrapper.find('[data-testid="combo-landscape"]').text()
    expect(combos).toContain("Combo data isn't loaded")
    expect(combos).not.toContain('By colour identity')
    expect(wrapper.find('[data-testid="game-changers"]').text()).toContain("isn't loaded")
  })

  it('reads an unknown game as not found', async () => {
    h.respond = () => {
      throw new ApiError('unknown game', 404)
    }
    const wrapper = await mountView()
    expect(wrapper.text()).toContain("There's no game called “mtg”")
  })
})
