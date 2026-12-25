import { beforeEach, describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import DeckBracket from '@/components/decks/DeckBracket.vue'
import type { DeckBracketEstimate } from '@/lib/api'
import { BRACKET_BAR } from '@/lib/bracket'

// The estimate itself is the server's, so what's under test here is that the panel is
// *honest*: it renders nothing for a deck the ladder doesn't describe, it never hides a
// category the response reported, it lists the cards a count was made of (so the number can
// be checked), and it always shows the caveats that make a floor a floor.
//
// It opens **collapsed** — two rows: the rung, and one chip per category — so these mostly
// come in pairs: what the condensed view must already say, and what expanding adds.

const query = vi.hoisted(() => ({
  pending: false,
  fetching: false,
  estimate: null as DeckBracketEstimate | null,
  publicCalls: 0,
  authedCalls: 0,
  enabled: null as { value: boolean } | null,
}))

vi.mock('@/composables/useDeckAnalysis', async () => {
  const { computed } = await import('vue')
  const result = () => ({
    data: computed(() => (query.pending ? undefined : { data: query.estimate })),
    isPending: computed(() => query.pending),
    isFetching: computed(() => query.fetching || query.pending),
  })
  return {
    useDeckBracketQuery: (_g: unknown, _d: unknown, enabled?: { value: boolean }) => {
      query.authedCalls += 1
      query.enabled = enabled ?? null
      return result()
    },
    usePublicDeckBracketQuery: (_h: unknown, _d: unknown, enabled?: { value: boolean }) => {
      query.publicCalls += 1
      query.enabled = enabled ?? null
      return result()
    },
  }
})

vi.mock('@/composables/useDetailModalLink', () => ({
  useDetailModalLink: () => ({
    hrefFor: (_kind: string, game: string, id: string) => `/cards/${game}/cards/${id}`,
    onActivate: () => {},
    warm: () => {},
  }),
}))

const LADDER = [
  { bracket: 1, label: 'Exhibition', description: 'Ultra-casual.' },
  { bracket: 2, label: 'Battlecruiser', description: 'Slower games.' },
  { bracket: 3, label: 'Clash', description: 'Up to three Game Changers.' },
  { bracket: 4, label: 'High-Power', description: 'Up to six Game Changers.' },
  { bracket: 5, label: 'Unlimited', description: 'No restrictions at all.' },
]

function makeEstimate(over: Partial<DeckBracketEstimate> = {}): DeckBracketEstimate {
  return {
    format_key: 'commander',
    format_label: 'Commander',
    bracket: 3,
    label: 'Clash',
    description: 'Up to three Game Changers.',
    ladder: LADDER,
    reasons: ['2 Game Changers — Rhystic Study and Smothering Tithe.'],
    caveats: [
      "Combos aren't counted here — the deck's combos read lists the ones it can assemble. " +
        'Brackets 1 to 3 allow no two-card combos, so a deck with one is at least bracket 4.',
      'The brackets are also about intent.',
    ],
    categories: [
      {
        signal: 'game_changer',
        label: 'Game Changers',
        description: 'Bracket 3 allows up to three.',
        count: 2,
        decisive: true,
        cards: [
          { card_id: 'rs', name: 'Rhystic Study', quantity: 1 },
          { card_id: 'st', name: 'Smothering Tithe', quantity: 2 },
        ],
      },
      {
        signal: 'fast_mana',
        label: 'Fast-mana Game Changers',
        description: 'Bracket 3 allows none.',
        count: 0,
        decisive: false,
        cards: [],
      },
      {
        signal: 'mass_land_denial',
        label: 'Mass land denial',
        description: 'Only bracket 5 allows it.',
        count: 0,
        decisive: false,
        cards: [],
      },
      {
        signal: 'extra_turn',
        label: 'Extra turns',
        description: 'At most one in brackets 1 to 3.',
        count: 0,
        decisive: false,
        cards: [],
      },
      {
        signal: 'tutor',
        label: 'Tutors',
        description: 'No bracket limits them.',
        count: 0,
        decisive: false,
        cards: [],
      },
    ],
    exhibition_possible: false,
    rules_as_of: '2026-12-14',
    rules_source:
      'https://magic.wizards.com/en/news/announcements/commander-brackets-beta-update-december-14-2026',
    ...over,
  }
}

beforeEach(() => {
  query.pending = false
  query.fetching = false
  query.estimate = makeEstimate()
  query.publicCalls = 0
  query.authedCalls = 0
  query.enabled = null
})

function mountPanel(props: Record<string, unknown> = {}) {
  return mount(DeckBracket, { props: { game: 'mtg', deckId: 7, ...props } })
}

/** Mount and open the disclosure — what a case asserting on the evidence needs. */
async function mountExpanded(props: Record<string, unknown> = {}) {
  const wrapper = mountPanel(props)
  await wrapper.get('button[aria-expanded]').trigger('click')
  return wrapper
}

describe('DeckBracket', () => {
  it('rests on two rows: the rung and its position on the ladder', () => {
    const wrapper = mountPanel()

    expect(wrapper.text()).toContain('Clash')
    // The ladder's position without the ladder — the strip itself is a detail.
    expect(wrapper.text()).toContain('Estimated bracket · 3 of 5')
    expect(wrapper.find('ol').exists()).toBe(false)
    // The bracket's own description is explanation, not a number to scan.
    expect(wrapper.text()).not.toContain('Up to three Game Changers.')
  })

  it('draws the whole ladder once expanded, with only the estimated rung filled', async () => {
    const wrapper = await mountExpanded()

    const rungs = wrapper.findAll('ol > li')
    expect(rungs).toHaveLength(5)
    expect(rungs.map((rung) => rung.text())).toEqual([
      '1 · Exhibition',
      '2 · Battlecruiser',
      '3 · Clash',
      '4 · High-Power',
      '5 · Unlimited',
    ])
    const filled = rungs.filter((rung) => rung.find('div').classes().includes(BRACKET_BAR[3]!))
    expect(filled).toHaveLength(1)
    expect(filled[0]!.text()).toBe('3 · Clash')
    // …and the sentence that says the number is a floor, not a verdict.
    expect(wrapper.text()).toContain("don't rule out")
  })

  it('summarizes every category while collapsed, zeroes included', () => {
    const wrapper = mountPanel()

    // The condensed view still names all five counts — an absent category would otherwise
    // have to be inferred from silence, and "0 mass land denial" is half the point.
    const chips = wrapper.findAll('ul > li')
    expect(chips.map((chip) => chip.findAll('span').map((part) => part.text()))).toEqual([
      ['Game Changers', '2'],
      ['Fast-mana Game Changers', '0'],
      ['Mass land denial', '0'],
      ['Extra turns', '0'],
      ['Tutors', '0'],
    ])
    // …but not the evidence behind them.
    expect(wrapper.text()).not.toContain('Rhystic Study')
    expect(wrapper.text()).not.toContain("What this can't see")
    expect(wrapper.findAll('a')).toHaveLength(0)
  })

  it('opens the details on demand and closes them again', async () => {
    const wrapper = mountPanel()
    const toggle = wrapper.get('button[aria-expanded]')

    expect(toggle.attributes('aria-expanded')).toBe('false')
    // The body is unmounted while collapsed, so the button must not advertise a region that
    // isn't in the accessibility tree — an aria-controls IDREF that resolves to nothing is
    // dropped, taking the relationship with it.
    expect(toggle.attributes('aria-controls')).toBeUndefined()

    await toggle.trigger('click')
    expect(toggle.attributes('aria-expanded')).toBe('true')
    // The reasons and the evidence are what expanding buys.
    expect(wrapper.text()).toContain('2 Game Changers')
    expect(wrapper.text()).toContain('Rhystic Study')
    // …and now the region it names exists.
    expect(wrapper.find(`#${toggle.attributes('aria-controls')}`).exists()).toBe(true)

    await toggle.trigger('click')
    expect(toggle.attributes('aria-expanded')).toBe('false')
    expect(wrapper.text()).not.toContain('Rhystic Study')
  })

  it('lists every category in the details, including the ones the deck holds none of', async () => {
    const wrapper = await mountExpanded()
    const sections = wrapper.findAll('section')

    // Five categories plus the caveats section.
    expect(sections.length).toBe(6)
    const text = wrapper.text()
    for (const label of [
      'Game Changers',
      'Fast-mana Game Changers',
      'Mass land denial',
      'Extra turns',
      'Tutors',
    ]) {
      expect(text).toContain(label)
    }
  })

  it('links each counted card so the number can be checked', async () => {
    const wrapper = await mountExpanded()
    const links = wrapper.findAll('a[href^="/cards/"]')

    expect(links).toHaveLength(2)
    expect(links[0]!.attributes('href')).toBe('/cards/mtg/cards/rs')
    expect(links[0]!.text()).toBe('Rhystic Study')
    // Copies are shown only where there's more than one — a "×1" on every chip is noise.
    expect(links[1]!.text()).toBe('Smothering Tithe ×2')
  })

  it('tones the fast-mana count when it decided the bracket, and lists its cards', async () => {
    const estimate = makeEstimate({ bracket: 4, label: 'High-Power' })
    const card = { card_id: 'mv', name: 'Mana Vault', quantity: 1 }
    Object.assign(estimate.categories[0]!, { count: 1, decisive: false, cards: [card] })
    Object.assign(estimate.categories[1]!, { count: 1, decisive: true, cards: [card] })
    query.estimate = estimate
    const wrapper = await mountExpanded()

    const [changers, fastMana] = wrapper.findAll('ul')[0]!.findAll('li')
    expect(fastMana!.text()).toContain('Fast-mana Game Changers')
    expect(fastMana!.findAll('span')[1]!.classes()).toContain('bg-amber-500/15')
    expect(changers!.findAll('span')[1]!.classes()).toContain('bg-muted')

    const section = wrapper.findAll('section')[1]!
    expect(section.get('h3').text()).toBe('Fast-mana Game Changers')
    expect(section.get('a').attributes('href')).toBe('/cards/mtg/cards/mv')
    expect(section.get('a').text()).toBe('Mana Vault')
  })

  it('says how many cards a capped list left out', async () => {
    const estimate = makeEstimate()
    estimate.categories[0]!.count = 9
    query.estimate = estimate

    expect((await mountExpanded()).text()).toContain('…and 7 more')
  })

  it('shows what the estimate could not see once expanded', async () => {
    const wrapper = await mountExpanded()

    expect(wrapper.text()).toContain("What this can't see")
    expect(wrapper.text()).toContain("Combos aren't counted here")
  })

  it('says which revision of the bracket rules it applies, linked to the source', async () => {
    const collapsed = mountPanel()
    expect(collapsed.find('[data-testid="bracket-rules-as-of"]').exists()).toBe(false)

    const wrapper = await mountExpanded()
    const line = wrapper.get('[data-testid="bracket-rules-as-of"]')
    expect(line.text()).toContain('Bracket rules as of')
    expect(line.get('time').attributes('datetime')).toBe('2026-12-14')
    // Formatted from the wire date the way the Comprehensive Rules' date is.
    expect(line.get('time').text()).toBe(
      new Date(2026, 11, 14).toLocaleDateString(undefined, {
        year: 'numeric',
        month: 'long',
        day: 'numeric',
      }),
    )
    const link = line.get('a')
    expect(link.attributes('href')).toBe(
      'https://magic.wizards.com/en/news/announcements/commander-brackets-beta-update-december-14-2026',
    )
    expect(link.attributes('target')).toBe('_blank')
    expect(link.attributes('rel')).toBe('noopener noreferrer')
  })

  it('hides the rules line for a cached body from before the fields existed', async () => {
    // The precon route is CDN-cached, so a fresh SPA can be handed an older body.
    const { rules_as_of: _asOf, rules_source: _source, ...stale } = makeEstimate()
    query.estimate = stale as DeckBracketEstimate

    const wrapper = await mountExpanded()
    expect(wrapper.text()).toContain("What this can't see")
    expect(wrapper.find('[data-testid="bracket-rules-as-of"]').exists()).toBe(false)
  })

  it('renders an estimated bracket 5 as a filled rung, leaving only bracket 1 greyed', async () => {
    query.estimate = makeEstimate({
      bracket: 5,
      label: 'Unlimited',
      description: 'No restrictions at all.',
      caveats: ['Bracket 5 (Unlimited) has no restrictions.'],
    })
    const wrapper = await mountExpanded()

    expect(wrapper.text()).toContain('Estimated bracket · 5 of 5')
    expect(wrapper.get('span.size-9').classes()).toContain('bg-rose-500/15')
    const rungs = wrapper.findAll('ol > li')
    const filled = rungs.filter((rung) => rung.find('div').classes().includes(BRACKET_BAR[5]!))
    expect(filled.map((rung) => rung.text())).toEqual(['5 · Unlimited'])
    // Only the rung a list can't establish is dimmed.
    const dimmed = rungs.filter((rung) =>
      rung.find('p').classes().includes('text-muted-foreground/60'),
    )
    expect(dimmed.map((rung) => rung.text())).toEqual(['1 · Exhibition'])
  })

  it('renders nothing for a deck the ladder does not describe', () => {
    query.estimate = null

    expect(mountPanel().text()).toBe('')
  })

  it('shows a one-line cue while the estimate is in flight, not a panel-sized skeleton', () => {
    query.pending = true
    const wrapper = mountPanel()

    expect(wrapper.text()).toContain('Estimating bracket…')
    // A cue, not the panel's own shape: no ladder, no chips, nothing to reflow when the
    // answer turns out to be "this isn't a Commander deck".
    expect(wrapper.find('ol').exists()).toBe(false)
    expect(wrapper.find('button[aria-expanded]').exists()).toBe(false)
  })

  it('selects the public read when a handle is given, and the authed one otherwise', () => {
    mountPanel()
    expect(query.authedCalls).toBe(1)
    expect(query.publicCalls).toBe(0)

    mountPanel({ handle: 'alice-0001' })
    expect(query.publicCalls).toBe(1)
    expect(query.authedCalls).toBe(1)
  })

  it("doesn't spend an Analytics request on a deck the ladder can't describe", () => {
    // The read shares a 30/min per-user bucket with the deck's stats, legality and goldfish,
    // and every format but Commander is a guaranteed null — so the client, which normalises
    // formats through the same mirrored table the server does, simply doesn't ask.
    mountPanel({ format: 'Modern' })
    expect(query.enabled!.value).toBe(false)

    mountPanel({ format: 'EDH' })
    expect(query.enabled!.value).toBe(true)

    mountPanel({ format: null })
    expect(query.enabled!.value).toBe(false)

    // An unstated format is not a claim that it isn't Commander, so it still asks.
    mountPanel()
    expect(query.enabled!.value).toBe(true)
  })
})
