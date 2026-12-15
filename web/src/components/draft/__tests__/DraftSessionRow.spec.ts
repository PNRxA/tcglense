import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { nextTick } from 'vue'
import type { DraftSessionSummary } from '@/lib/api'
import DraftSessionRow from '../DraftSessionRow.vue'

// A draft on the hub: the same pick label as the session's header (the pick within the pack),
// a singular "pack" for a one-pack draft, and a delete confirmation that keeps keyboard focus.

function summary(over: Partial<DraftSessionSummary> = {}): DraftSessionSummary {
  return {
    id: 4,
    product_id: '900002',
    product_name: 'Dummy Play Booster',
    players: 8,
    packs_per_player: 3,
    status: 'drafting',
    round: 2,
    pick_number: 19,
    pick_in_round: 4,
    deck_id: null,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    ...over,
  }
}

function mountRow(draft: DraftSessionSummary) {
  return mount(DraftSessionRow, {
    props: { game: 'mtg', draft },
    global: { stubs: { RouterLink: { template: '<a><slot /></a>' } } },
    attachTo: document.body,
  })
}

describe('DraftSessionRow', () => {
  it('shows the pick within the pack, never the draft-wide pick number', () => {
    const wrapper = mountRow(summary())
    expect(wrapper.text()).toContain('Pack 2 of 3 · pick 4 · 8 players')
    expect(wrapper.text()).not.toContain('pick 19')
    wrapper.unmount()
  })

  it('says "pack" for a one-pack draft', () => {
    const wrapper = mountRow(summary({ status: 'complete', packs_per_player: 1 }))
    expect(wrapper.text()).toContain('8 players · 1 pack each')
    wrapper.unmount()
  })

  it('moves focus into the delete confirmation and back on cancel', async () => {
    const wrapper = mountRow(summary())
    await wrapper.get('[data-delete-ask]').trigger('click')
    await nextTick()
    await nextTick()
    expect(document.activeElement).toBe(wrapper.get('[data-delete-cancel]').element)
    expect(wrapper.get('[role="status"]').text()).toContain('Delete this draft?')
    await wrapper.get('[data-delete-cancel]').trigger('click')
    await nextTick()
    await nextTick()
    expect(document.activeElement).toBe(wrapper.get('[data-delete-ask]').element)
    wrapper.unmount()
  })
})
