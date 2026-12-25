import { describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import type { Deck } from '@/lib/api'
import DeckTile from '../DeckTile.vue'

vi.mock('@/composables/useCurrency', () => ({ useCurrency: () => ({ formatUsd: () => null }) }))

function mountTile(rotation: Deck['rotation']) {
  const deck = { id: 7, game: 'mtg', name: 'Brew', card_count: 60, rotation } as Deck
  return mount(DeckTile, {
    props: { deck, game: 'mtg', folders: [] },
    global: {
      stubs: {
        RouterLink: { template: '<a><slot /></a>' },
        DeckIdentity: true,
        DropdownMenu: true,
      },
    },
  })
}

describe('DeckTile rotation badge', () => {
  it('says how many cards leave Standard and when', () => {
    const wrapper = mountTile({ rotates_on: '2030-02-03', cards: 12, copies: 31 })
    const badge = wrapper.get('[title="12 cards (31 copies) leave Standard on February 3, 2030"]')
    expect(badge.text()).toBe('12 cards leave Standard on Feb 3, 2030')
    expect(badge.classes()).toContain('text-warning')
  })

  it('draws nothing on null', () => {
    expect(mountTile(null).text()).not.toContain('Standard')
  })
})
