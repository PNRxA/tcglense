import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { ApiError } from '@/lib/api'
import DeckGroupOdds from '@/components/decks/DeckGroupOdds.vue'
import type { OddsConditionDraft as OddsDraft } from '@/lib/deckOdds'
import type { DeckGroupOdds as Odds, DeckOddsParams, DeckSection } from '@/lib/api'

// The editor sends only complete conditions, reads the joint odds off the curve at the
// parent's depth (never refetching per slider tick), and carries the server's caveats and
// the role floor through to the page.

const captured = vi.hoisted(() => ({
  params: null as Ref<DeckOddsParams> | null,
  enabled: null as Ref<boolean> | null,
  mode: '' as string,
  // Set to an earlier request's params to model `keepPreviousData` mid-refetch: the panel
  // is handed the previous answer, flagged as placeholder data.
  placeholderFrom: null as DeckOddsParams | null,
  // Set `.value` to make the query fail with this error (a ref, once the mock is built).
  error: { value: null } as { value: Error | null },
  // Every params value the query key has held, in order — one per request it would send.
  keys: [] as string[],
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
  const { computed, ref, watch } = await import('vue')
  captured.error = ref<Error | null>(null)
  const hook =
    (mode: string) =>
    (_a: unknown, _b: unknown, params: Ref<DeckOddsParams>, enabled: Ref<boolean>) => {
      captured.params = params
      captured.enabled = enabled
      captured.mode = mode
      watch(
        () => (enabled.value ? JSON.stringify(params.value) : null),
        (key) => {
          if (key) captured.keys.push(key)
        },
        { immediate: true },
      )
      return {
        data: computed(() => answer(captured.placeholderFrom ?? params.value)),
        isPlaceholderData: computed(() => (params.value, captured.placeholderFrom !== null)),
        isFetching: computed(() => (params.value, captured.placeholderFrom !== null)),
        isError: computed(() => captured.error.value !== null),
        error: computed(() => captured.error.value),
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

/** Let the editor's debounce land, so the query key catches up with the rows. */
async function settle() {
  vi.advanceTimersByTime(300)
  await flushPromises()
}

beforeEach(() => {
  vi.useFakeTimers()
  captured.placeholderFrom = null
  captured.error.value = null
  captured.keys = []
})

afterEach(() => {
  vi.useRealTimers()
})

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
    await settle()
    expect(captured.enabled?.value).toBe(true)
    expect(captured.params?.value).toEqual({ conditions: '1:lands', sections: undefined })
    // curve[9] = 10%: the parent's tenth card, not the server's default seven.
    expect(wrapper.text()).toContain('10%')
    expect(wrapper.text()).toContain('all conditions')
    expect(wrapper.text()).toContain('Matches 24 cards in the library')
    expect(wrapper.text()).toContain('Drawn from the library only.')

    // The slider reads off the curve at once — no debounce, no new request.
    await wrapper.setProps({ cardsSeen: 20 })
    expect(wrapper.text()).toContain('20%')
    await settle()
    expect(captured.params?.value.conditions).toBe('1:lands')
    expect(captured.keys).toHaveLength(1)
  })

  it('follows the parent library selection and caps the conditions at four', async () => {
    const wrapper = mountPanel({ librarySectionIds: [1] })
    for (let i = 0; i < 4; i += 1) await addButton(wrapper).trigger('click')
    await settle()
    expect(captured.params?.value.sections).toEqual([1])
    expect(captured.params?.value.conditions.split(';')).toHaveLength(4)
    expect(addButton(wrapper).attributes('disabled')).toBeDefined()

    await wrapper.find('button[aria-label="Remove condition 1"]').trigger('click')
    await settle()
    expect(captured.params?.value.conditions.split(';')).toHaveLength(3)
  })

  it('selects the public or precon mirror once, at mount', () => {
    mountPanel({ handle: 'alice-0001' })
    expect(captured.mode).toBe('public')
    mountPanel({ deckId: undefined, preconSlug: 'some-precon' })
    expect(captured.mode).toBe('precon')
  })

  it('shows no per-row result off placeholder data, whose rows sat elsewhere', async () => {
    const wrapper = mountPanel()
    await addButton(wrapper).trigger('click')
    await addButton(wrapper).trigger('click')
    await settle()
    expect(wrapper.text().match(/Matches 24 cards/g)).toHaveLength(2)

    // Removing the first row refetches; until the answer lands the previous (two-row)
    // response is the placeholder, and row one of it is not the remaining row's answer.
    captured.placeholderFrom = { ...captured.params!.value }
    await wrapper.find('button[aria-label="Remove condition 1"]').trigger('click')
    await settle()
    expect(wrapper.text()).not.toContain('Matches')
    // The joint figure stays up, dimmed, as the refetch cue.
    expect(wrapper.text()).toContain('all conditions')
  })

  it('keeps "At most" valid when "At least" is raised past it', async () => {
    const wrapper = mountPanel()
    await addButton(wrapper).trigger('click')
    const [atLeast, atMost] = wrapper.findAll('input[type="number"]')
    await atMost!.setValue('2')
    await settle()
    expect(captured.params?.value.conditions).toBe('1-2:lands')
    await atLeast!.setValue('4')
    await settle()
    expect(captured.params?.value.conditions).toBe('4-4:lands')
    expect(wrapper.text()).not.toContain('Choose a section.')
  })

  it('drops a section that no longer exists from its draft', async () => {
    const wrapper = mountPanel({
      sections: [...SECTIONS, { id: 2, name: 'Ramp', position: 1, is_maybeboard: false }],
    })
    await addButton(wrapper).trigger('click')
    // Set the draft to a section by reaching into the row's state the Select writes.
    const vm = wrapper.vm as unknown as { $: { setupState: { conditions: OddsDraft[] } } }
    const draft = vm.$.setupState.conditions[0]!
    draft.kind = 'section'
    draft.section = 'Ramp'
    await settle()
    expect(captured.params?.value.conditions).toBe('1:section:Ramp')

    await wrapper.setProps({ sections: SECTIONS })
    expect(draft.section).toBe('')
    expect(captured.enabled?.value).toBe(false)
    expect(wrapper.text()).toContain('Choose a section.')
  })
  it('debounces the editor into one request, hiding per-row results meanwhile', async () => {
    const wrapper = mountPanel()
    await addButton(wrapper).trigger('click')
    // Nothing is asked until the debounce lands.
    expect(captured.enabled?.value).toBe(false)
    await settle()
    expect(captured.keys).toEqual([JSON.stringify({ conditions: '1:lands' })])
    expect(wrapper.text()).toContain('Matches 24 cards in the library')

    const [atLeast] = wrapper.findAll('input[type="number"]')
    for (const value of ['2', '3', '4']) {
      await atLeast!.setValue(value)
      vi.advanceTimersByTime(100)
    }
    // Mid-debounce: the request still names '1:lands', so its rows are not shown against the
    // edited row, and the joint figure stays up as the dimmed cue.
    expect(captured.params?.value.conditions).toBe('1:lands')
    expect(wrapper.text()).not.toContain('Matches')
    expect(wrapper.text()).toContain('all conditions')
    await settle()
    expect(captured.keys).toEqual([
      JSON.stringify({ conditions: '1:lands' }),
      JSON.stringify({ conditions: '4:lands' }),
    ])
    expect(wrapper.text()).toContain('Matches 24 cards in the library')
  })

  it('stops asking the moment the last condition is removed', async () => {
    const wrapper = mountPanel()
    await addButton(wrapper).trigger('click')
    await settle()
    expect(captured.enabled?.value).toBe(true)
    await wrapper.find('button[aria-label="Remove condition 1"]').trigger('click')
    // No debounce on the way out.
    expect(captured.enabled?.value).toBe(false)
    expect(wrapper.text()).not.toContain('all conditions')
    await settle()
    expect(captured.enabled?.value).toBe(false)
    expect(captured.keys).toHaveLength(1)
  })

  it("shows the server's sentence for a refused question or the rate limit", async () => {
    const wrapper = mountPanel()
    await addButton(wrapper).trigger('click')
    await settle()
    captured.error.value = new ApiError('at most 20 card names in one group', 422)
    await flushPromises()
    expect(wrapper.text()).toContain('at most 20 card names in one group')

    captured.error.value = new ApiError('too many requests — try again in a minute', 429)
    await flushPromises()
    expect(wrapper.text()).toContain('too many requests — try again in a minute')
    expect(wrapper.text()).not.toContain('all conditions')

    captured.error.value = new ApiError('internal error', 500)
    await flushPromises()
    expect(wrapper.text()).toContain("These odds couldn't be worked out.")
    expect(wrapper.text()).not.toContain('internal error')
  })
})
