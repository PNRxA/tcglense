import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import PlayZonePile from '../PlayZonePile.vue'
import type { PlayCardView } from '@/lib/api/play'

// The pile tile carries two independent chips: the revealed library top's eye (#795) and the
// "something in here carries counters" mark (a suspended card deep in exile). Neither replaces
// the other, and the tile's accessible name says both.

function shown(id: number): PlayCardView {
  return {
    id,
    def: null,
    owner: 1,
    controller: 1,
    zone: 'library',
    tapped: false,
    face_down: false,
    face_index: 0,
    revealed: true,
    shown_to: [],
    counters: {},
    commander_casts: 0,
    x: 0.5,
    y: 0.5,
    attached_to: null,
    power_toughness: null,
    visible_to: null,
  }
}

describe('PlayZonePile', () => {
  it('shows a revealed library top and a marked pile side by side, both in the label', () => {
    const pile = mount(PlayZonePile, {
      props: {
        zone: 'library',
        count: 40,
        game: 'mtg',
        thumb: false,
        revealed: [shown(1), shown(2)],
        marked: 1,
      },
    })
    expect(pile.find('[data-play-revealed]').text()).toBe('2')
    expect(pile.find('[data-play-pile-marked]').text()).toBe('●1')
    const label = pile.attributes('aria-label') ?? ''
    expect(label.startsWith('Library, 40 cards, ')).toBe(true)
    expect(label.endsWith(', 1 with counters')).toBe(true)
  })

  it('shows neither chip on a plain pile', () => {
    const pile = mount(PlayZonePile, {
      props: { zone: 'exile', count: 3, game: 'mtg', thumb: false },
    })
    expect(pile.find('[data-play-revealed]').exists()).toBe(false)
    expect(pile.find('[data-play-pile-marked]').exists()).toBe(false)
    expect(pile.attributes('aria-label')).toBe('Exile, 3 cards')
  })
})
