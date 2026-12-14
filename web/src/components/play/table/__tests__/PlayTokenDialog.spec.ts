import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import PlayTokenDialog from '../PlayTokenDialog.vue'
import { usePlayTable, type PlayTableApi } from '@/composables/usePlayTable'
import { usePlayRoomStore } from '@/stores/playRoom'
import type { PlaySeatSnapshot, PlaySnapshot } from '@/lib/api/play'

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
    hand_count: 0,
    hand: [],
    battlefield: [],
    graveyard: [],
    exile: [],
    command: [],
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
})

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
})
