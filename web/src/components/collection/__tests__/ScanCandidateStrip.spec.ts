import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import type { CardFace, ScanMatch } from '@/lib/api'
import CardImage from '@/components/cards/CardImage.vue'
import { makeCard } from '@/test/fixtures'
import ScanCandidateStrip from '../ScanCandidateStrip.vue'

describe('ScanCandidateStrip', () => {
  it('shows the matched face, only for a card whose faces have their own images', async () => {
    const faces = [{}, {}] as CardFace[]
    const candidates: ScanMatch[] = [
      { card: makeCard('dfc', { layout: 'transform', faces }), distance: 10, face_index: 1 },
      { card: makeCard('front', { layout: 'transform', faces }), distance: 12, face_index: 0 },
      { card: makeCard('split', { layout: 'split', faces }), distance: 14, face_index: 1 },
    ]
    const wrapper = mount(ScanCandidateStrip, {
      props: { game: 'mtg', candidates, selectedId: 'dfc', disabled: false },
    })
    expect(wrapper.findAllComponents(CardImage).map((image) => image.props('face'))).toEqual([
      1,
      undefined,
      undefined,
    ])
    await wrapper.findAll('button')[1]!.trigger('click')
    expect(wrapper.emitted('pick')?.[0]).toEqual([candidates[1]!.card])
  })

  it('shows the closest eight, plus the selected one wherever it ranked', () => {
    const candidates: ScanMatch[] = Array.from({ length: 25 }, (_, i) => ({
      card: makeCard(`c${i}`),
      distance: i,
      face_index: 0,
    }))
    const wrapper = mount(ScanCandidateStrip, {
      props: { game: 'mtg', candidates, selectedId: 'c20', disabled: false },
    })
    expect(wrapper.findAllComponents(CardImage).map((image) => image.props('id'))).toEqual([
      ...candidates.slice(0, 8).map(({ card }) => card.id),
      'c20',
    ])
  })
})
