import { describe, expect, it, vi } from 'vitest'
import type { Ref } from 'vue'
import { mount } from '@vue/test-utils'
import DeckGroupOdds from '@/components/decks/DeckGroupOdds.vue'
import type { DeckGroupOdds as Odds, DeckOddsParams, DeckSection } from '@/lib/api'

// The editor sends only complete conditions, reads the joint odds off the curve at the
// parent's depth (never refetching per slider tick), and carries the server's caveats and
// the role floor through to the page.

const captured = vi.hoisted(() => ({
  params: null as Ref<DeckOddsParams> | null,
  enabled: null as Ref<boolean> | null,
  mode: '' as string,
}))

function answer(params: DeckOddsParams): Odds | undefined {
  if (!params.conditions) return undefined
  const roles = params.conditions.includes('role:')
  return {
    library_size: 60,
    library_section_ids: [1],
    default_library_section_ids: [1],
    command_zone_copies: 0,
    cards_seen: 7,
    probability: 0.07,
    curve: Array.from({ length: 30 }, (_, index) => (index + 1) / 100),
    conditions: params.conditions.split(';').map((piece) => ({
      group: { kind: 'lands' as const },
      label: piece,
      min: 1,
      max: null,
      copies: 24,
      probability: 0.9,
      unmatched_names: [],
      is_floor: piece.includes('role:'),
    })),
    is_floor: roles,
    caveats: ['Drawn from the library only.'],
  }
}

vi.mock('@/composables/useDeckAnalysis', async () => {
  const { computed } = await import('vue')
  const hook =
    (mode: string) =>
    (_a: unknown, _b: unknown, params: Ref<DeckOddsParams>, enabled: Ref<boolean>) => {
      captured.params = params
      captured.enabled = enabled
      captured.mode = mode
      return {
        data: computed(() => answer(params.value)),
        isFetching: computed(() => false),
        isError: computed(() => false),
      }
    }
  return {
    useDeckOddsQuery: hook('deck'),
    usePublicDeckOddsQuery: hook('public'),
    usePreconOddsQuery: hook('precon'),
  }
})

const SECTIONS: DeckSection[] = [{ id: 1, name: 'Main', position: 0, is_maybeboard: false }]

function mountPanel(props: Record<string, unknown> = {}) {
  return mount(DeckGroupOdds, {
    props: {
      game: 'mtg',
      deckId: 7,
      sections: SECTIONS,
      librarySectionIds: null,
      cardNames: ['Sol Ring'],
      cardsSeen: 10,
      ...props,
    },
  })
}

function addButton(wrapper: ReturnType<typeof mountPanel>) {
  return wrapper.findAll('button').find((b) => b.text().includes('Add a condition'))!
}

describe('DeckGroupOdds', () => {
  it('asks nothing until a condition exists', () => {
    const wrapper = mountPanel()
    expect(captured.mode).toBe('deck')
    expect(captured.enabled?.value).toBe(false)
    expect(wrapper.text()).not.toContain('all conditions')
  })

  it('sends the encoded conditions and reads the curve at the parent depth', async () => {
    const wrapper = mountPanel()
    await addButton(wrapper).trigger('click')
    expect(captured.enabled?.value).toBe(true)
    expect(captured.params?.value).toEqual({ conditions: '1:lands', sections: undefined })
    // curve[9] = 10%: the parent's tenth card, not the server's default seven.
    expect(wrapper.text()).toContain('10%')
    expect(wrapper.text()).toContain('all conditions')
    expect(wrapper.text()).toContain('Matches 24 cards in the library')
    expect(wrapper.text()).toContain('Drawn from the library only.')

    await wrapper.setProps({ cardsSeen: 20 })
    expect(wrapper.text()).toContain('20%')
    expect(captured.params?.value.conditions).toBe('1:lands')
  })

  it('follows the parent library selection and caps the conditions at four', async () => {
    const wrapper = mountPanel({ librarySectionIds: [1] })
    for (let i = 0; i < 4; i += 1) await addButton(wrapper).trigger('click')
    expect(captured.params?.value.sections).toEqual([1])
    expect(captured.params?.value.conditions.split(';')).toHaveLength(4)
    expect(addButton(wrapper).attributes('disabled')).toBeDefined()

    await wrapper.find('button[aria-label="Remove condition 1"]').trigger('click')
    expect(captured.params?.value.conditions.split(';')).toHaveLength(3)
  })

  it('selects the public or precon mirror once, at mount', () => {
    mountPanel({ handle: 'alice-0001' })
    expect(captured.mode).toBe('public')
    mountPanel({ deckId: undefined, preconSlug: 'some-precon' })
    expect(captured.mode).toBe('precon')
  })
})
