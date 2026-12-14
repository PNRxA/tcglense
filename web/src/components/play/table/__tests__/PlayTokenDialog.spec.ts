import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import PlayTokenDialog from '../PlayTokenDialog.vue'
import { usePlayTable, type PlayTableApi } from '@/composables/usePlayTable'
import { usePlayRoomStore } from '@/stores/playRoom'
import type { PlaySeatSnapshot, PlaySnapshot } from '@/lib/api/play'
import type { Card } from '@/lib/api'

const previewCards = vi.hoisted(() => vi.fn<typeof import('@/lib/api').previewCards>())
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  previewCards,
}))

// A token is made with no position: the server files each copy into the next free slot of
// the row for its type line (\`engine::layout\`), side by side — never a hard-coded spot that
// piles every token on one place.

const MINE = 1

function seat(): PlaySeatSnapshot {
  return {
    id: MINE,
    seat_index: 0,
    name: 'Ana',
    is_host: true,
    is_assistant: false,
    deck_name: null,
    life: 40,
    counters: {},
    commander_damage: {},
    out: false,
    flags: [],
    connected: true,
    library_count: 92,
    library_top: [],
    keeps_top_revealed: false,
    hand_count: 0,
    hand: [],
    battlefield: [],
    graveyard: [],
    exile: [],
    command: [],
    sideboard_count: 0,
    sideboard: [],
  }
}

function snapshot(): PlaySnapshot {
  return {
    version: 1,
    status: 'playing',
    format: 'commander',
    starting_life: 40,
    viewer_seat: MINE,
    seats: [seat()],
    cards: [],
    turn: { number: 1, active_seat: MINE, phase: 'main1' },
    log: [],
    table: { monarch: null, initiative: null, day_night: null },
    winner: null,
  }
}

const mounted: Array<{ unmount: () => void }> = []

async function mountDialog() {
  const store = usePlayRoomStore()
  store.handleMessage({ type: 'snapshot', snapshot: snapshot() })
  const send = vi.spyOn(store, 'send').mockReturnValue(1)
  let api!: PlayTableApi
  const Host = defineComponent({
    setup() {
      api = usePlayTable()
      return () => h(PlayTokenDialog)
    },
  })
  mounted.push(
    mount(Host, { global: { plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] } }),
  )
  api.tokenOpen.value = true
  await nextTick()
  await nextTick()
  return { send }
}

function buttons(label: string): HTMLElement[] {
  return [...document.body.querySelectorAll('button')].filter(
    (button) => button.textContent?.trim() === label,
  )
}

beforeEach(() => {
  setActivePinia(createPinia())
  previewCards.mockReset()
  previewCards.mockResolvedValue({ data: [], has_more: false })
})

function result(overrides: Partial<Card> = {}): Card {
  return {
    id: 'tok-1',
    name: 'Soldier',
    set_code: 'tm21',
    set_name: 'M21 Tokens',
    collector_number: '1',
    rarity: 'common',
    lang: 'en',
    released_at: null,
    mana_cost: null,
    cmc: 0,
    type_line: 'Token Creature — Soldier',
    oracle_text: null,
    power: '1',
    toughness: '1',
    loyalty: null,
    color_identity: ['W'],
    colors: ['W'],
    layout: 'token',
    prices: {} as Card['prices'],
    has_image: false,
    drop_name: null,
    drop_slug: null,
    drop_noun: null,
    secret_lair_bonus: false,
    secret_lair_spend_incentive: false,
    faces: [],
    legalities: null,
    ...overrides,
  }
}

function click(label: string) {
  buttons(label)[0]?.dispatchEvent(new Event('click', { bubbles: true }))
}

function input(selector: string, value: string) {
  const element = document.body.querySelector<HTMLInputElement>(selector)
  expect(element).not.toBeNull()
  element!.value = value
  element!.dispatchEvent(new Event('input', { bubbles: true }))
}

/** Let the query run and its result render. */
async function settle() {
  for (let i = 0; i < 6; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0))
    await nextTick()
  }
}

/** The `q` of the latest catalog search. */
function lastQuery(): string | undefined {
  const calls = previewCards.mock.calls
  return calls[calls.length - 1]?.[1]?.q
}

afterEach(() => {
  while (mounted.length) mounted.pop()?.unmount()
  document.body.innerHTML = ''
  vi.restoreAllMocks()
})

describe('PlayTokenDialog', () => {
  it('makes a written-out token with no position, for the server to slot', async () => {
    const { send } = await mountDialog()
    buttons('Write one out')[0]?.dispatchEvent(new Event('click', { bubbles: true }))
    await nextTick()
    const input = document.body.querySelector<HTMLInputElement>('input[placeholder="Treasure"]')
    expect(input).not.toBeNull()
    input!.value = 'Treasure'
    input!.dispatchEvent(new Event('input', { bubbles: true }))
    await nextTick()
    input!.closest('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    await nextTick()
    expect(send).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'create_token', name: 'Treasure', x: null, y: null }),
    )
  })

  it('searches ordinary tokens by default, through the count-free preview', async () => {
    await mountDialog()
    input('input[aria-label="Token name"]', 'Soldier')
    await settle()
    expect(previewCards).toHaveBeenCalledWith(
      expect.any(String),
      { q: 't:token (Soldier)', limit: 12 },
      expect.anything(),
    )
  })

  it('does not search below two letters', async () => {
    await mountDialog()
    input('input[aria-label="Token name"]', 'S')
    await settle()
    expect(previewCards).not.toHaveBeenCalled()
  })

  it('searches emblems, dungeons and helper cards in their own mode', async () => {
    await mountDialog()
    click('Emblems & helpers')
    await nextTick()
    input('input[aria-label="Token name"]', 'Ajani')
    await settle()
    expect(lastQuery()).toBe('(t:emblem or t:dungeon or t:card) -layout:art_series (Ajani)')
  })

  it('searches any card, and says the result is a token', async () => {
    await mountDialog()
    click('Copy any card')
    await nextTick()
    expect(document.body.textContent).toContain('stops existing when it leaves the battlefield')
    input('input[aria-label="Card name"]', 'Bolt')
    await settle()
    expect(lastQuery()).toBe('not:token -layout:emblem -layout:art_series unique:cards (Bolt)')
  })

  it('sends a picked printing inside the engine bounds, count clamped', async () => {
    previewCards.mockResolvedValue({
      data: [
        result({
          id: 'long-1',
          has_image: true,
          name: 'N'.repeat(150),
          type_line: 'T'.repeat(150),
        }),
      ],
      has_more: false,
    })
    const { send } = await mountDialog()
    click('Copy any card')
    await nextTick()
    input('input[aria-label="How many tokens"]', '99')
    input('input[aria-label="Card name"]', 'Long')
    await settle()
    const pick = [...document.body.querySelectorAll('li button')][0]
    expect(pick).toBeDefined()
    pick!.dispatchEvent(new Event('click', { bubbles: true }))
    await nextTick()
    const calls = send.mock.calls
    const action = calls[calls.length - 1]?.[0] as Record<string, unknown>
    expect(action).toMatchObject({ type: 'create_token', card_id: 'long-1', count: 20 })
    expect(Array.from(action.name as string).length).toBeLessThanOrEqual(120)
    expect(Array.from(action.type_line as string).length).toBeLessThanOrEqual(120)
  })

  it('falls back to a text card when a helper quick pick has no printing', async () => {
    const { send } = await mountDialog()
    click('Emblems & helpers')
    await nextTick()
    click('Monarch')
    await settle()
    expect(lastQuery()).toBe('(t:emblem or t:dungeon or t:card) -layout:art_series (Monarch)')
    click('Make “The Monarch” as a text card')
    await nextTick()
    expect(send).toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'create_token',
        name: 'The Monarch',
        card_id: null,
        type_line: 'Card',
        power_toughness: null,
        count: 1,
      }),
    )
  })
})
