import { describe, expect, it } from 'vitest'
import { defineComponent } from 'vue'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import LeagueDeckRecordsTable from '../LeagueDeckRecordsTable.vue'
import type { LeagueDeckRecord } from '@/lib/api'

// A deck record links to the deck page; a commander-only record opens its card in the card modal
// over the league page (the card page stays the href); an unknown deck is plain text.
const Page = defineComponent({ template: '<div />' })

function record(over: Partial<LeagueDeckRecord> = {}): LeagueDeckRecord {
  return {
    league_player_id: 1,
    player_name: 'Ada',
    deck_id: null,
    deck_name: null,
    commander_card_id: null,
    commander_name: null,
    played: 1,
    wins: 1,
    losses: 0,
    draws: 0,
    win_rate: null,
    ...over,
  }
}

async function render(records: LeagueDeckRecord[]) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/tools/:game/leagues/:leagueId', component: Page },
      { path: '/decks/:game/:id', component: Page },
      { path: '/cards/:game/cards/:id', component: Page },
    ],
  })
  await router.push('/tools/mtg/leagues/7')
  await router.isReady()
  const wrapper = mount(LeagueDeckRecordsTable, {
    props: { records, game: 'mtg' },
    global: { plugins: [router] },
  })
  return { wrapper, router }
}

function rowHeader(wrapper: Awaited<ReturnType<typeof render>>['wrapper'], name: string) {
  const row = wrapper.findAll('tbody th').find((th) => th.text().includes(name))
  if (!row) throw new Error(`no row for ${name}`)
  return row
}

describe('LeagueDeckRecordsTable', () => {
  it("opens a commander-only record's card in the modal over the league page", async () => {
    const { wrapper, router } = await render([
      record({ commander_card_id: 'edgar', commander_name: 'Edgar Markov' }),
    ])
    const a = rowHeader(wrapper, 'Edgar Markov').get('a')
    expect(a.attributes('href')).toBe('/cards/mtg/cards/edgar')
    await a.trigger('click', { button: 0 })
    await new Promise((r) => setTimeout(r))
    expect(router.currentRoute.value.path).toBe('/tools/mtg/leagues/7')
    expect(router.currentRoute.value.query).toMatchObject({ card: 'edgar' })
  })

  it('links a deck record to its deck page', async () => {
    const { wrapper } = await render([
      record({ deck_id: 5, deck_name: 'Atraxa', commander_card_id: 'atraxa' }),
    ])
    expect(rowHeader(wrapper, 'Atraxa').get('a').attributes('href')).toBe('/decks/mtg/5')
  })

  it('leaves an unknown deck as plain text', async () => {
    const { wrapper } = await render([record()])
    const th = rowHeader(wrapper, 'Unknown deck')
    expect(th.find('a').exists()).toBe(false)
  })
})
