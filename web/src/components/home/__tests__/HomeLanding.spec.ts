import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type DOMWrapper, type VueWrapper } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { PublicConfig } from '@/lib/api/generated'
import { ASSISTANT_ADD_EXAMPLE } from '@/lib/assistantAdd'
import { useAuthStore } from '@/stores/auth'
import HomeLanding from '../HomeLanding.vue'

// Every read the page makes, by the api function its hook calls: the config (it gates the AI
// assistant's tile), the games registry, and the three live panels' public reads.
const mocks = vi.hoisted(() => {
  const read = () => vi.fn<(...args: unknown[]) => Promise<unknown>>()
  return {
    getConfig: read(),
    listGames: read(),
    listSets: read(),
    getMarketTrends: read(),
    getReleaseCalendar: read(),
  }
})

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  ...mocks,
}))

function config(over: Partial<PublicConfig> = {}): PublicConfig {
  return {
    maintenance_mode: false,
    turnstile_site_key: null,
    public_site_url: null,
    min_app_version: null,
    app_auth_redirect_uris: [],
    signups_enabled: true,
    signups_disabled_message: null,
    alerts_email_enabled: false,
    oauth_enabled: false,
    mcp_enabled: false,
    mcp_url: null,
    printers_enabled: false,
    life_devices_enabled: false,
    card_displays_enabled: false,
    life_voice_print_enabled: false,
    ...over,
  }
}

// The search box has its own spec (and its own queries); here it records the games it was handed.
const SearchBoxStub = {
  name: 'UniversalSearchBox',
  props: ['games'],
  template: '<div data-test="universal-search" :data-games="games.length" />',
}

const mover = (id: string, change_usd: string) => ({
  card: { id, name: `Card ${id}`, set_code: 'abc', collector_number: '1', has_image: false },
  foil: false,
  price_now: '10.00',
  price_prev: '9.00',
  change_usd,
  change_pct: 1,
})
const trends = (gainers: object[], losers: object[], baseline: string | null = '2026-12-18') => ({
  window: 'week',
  min_price_usd: '1.00',
  singles: { baseline, gainers, losers },
  sealed: { gainers: [], losers: [] },
})
const set = (code: string, released_at: string, over: object = {}) => ({
  code,
  name: `Set ${code}`,
  released_at,
  card_count: 100,
  icon_svg_uri: null,
  parent_set_code: null,
  ...over,
})
const NO_RELEASES = { from: '2026-01-01', to: '2026-02-01', sets: [], secret_lair_drops: [] }

beforeEach(() => {
  mocks.getConfig.mockReset().mockResolvedValue(config())
  mocks.listGames.mockReset().mockResolvedValue({ data: [{ id: 'mtg', name: 'Magic' }] })
  mocks.listSets.mockReset().mockResolvedValue({ data: [set('one', '2024-01-01')] })
  mocks.getMarketTrends
    .mockReset()
    .mockResolvedValue(trends([mover('up', '4.00')], [mover('down', '-3.00')]))
  mocks.getReleaseCalendar.mockReset().mockResolvedValue(NO_RELEASES)
})

afterEach(() => {
  vi.unstubAllGlobals()
})

// Signed-in visitors get the dashboard instead (HomeView.spec, HomeOverview.spec).
async function mountHome(authState: 'guest' | 'unresolved' = 'guest') {
  const pinia = createPinia()
  setActivePinia(pinia)
  if (authState === 'guest') useAuthStore().sessionResolved = true
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:all(.*)*', component: { template: '<div />' } }],
  })
  await router.push('/')
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(HomeLanding, {
    global: {
      plugins: [pinia, router, [VueQueryPlugin, { queryClient }]],
      stubs: { UniversalSearchBox: SearchBoxStub },
    },
  })
  await flushPromises()
  await flushPromises()
  return wrapper
}

function byHeading(wrapper: VueWrapper, selector: string, heading: string) {
  return wrapper
    .findAll(selector)
    .find((block) => block.find('h2, h3').exists() && block.find('h2, h3').text() === heading)
}
/** A live panel, by its title. */
function panel(wrapper: VueWrapper, title: string) {
  const found = byHeading(wrapper, 'section section, div > section', title)
  if (!found) throw new Error(`missing panel: ${title}`)
  return found
}
/** A feature tile, by its title. */
function tile(wrapper: VueWrapper, title: string) {
  const found = byHeading(wrapper, 'article', title)
  if (!found) throw new Error(`missing tile: ${title}`)
  return found
}
const demo = (block: DOMWrapper<Element>) => block.find(':scope > div[aria-hidden="true"]')
const INTERACTIVE = 'a, button, input, select, textarea, [tabindex], [aria-live]'

describe('HomeLanding hero', () => {
  it('has one h1, then the search box with the games registry, for every visitor', async () => {
    for (const state of ['guest', 'unresolved'] as const) {
      const wrapper = await mountHome(state)
      expect(wrapper.findAll('h1').map((h) => h.text())).toEqual([
        'Your collection, priced every day.',
      ])
      const box = wrapper.find('[data-test="universal-search"]')
      expect(box.attributes('data-games')).toBe('1')
      expect(
        wrapper.find('h1').element.compareDocumentPosition(box.element) &
          Node.DOCUMENT_POSITION_FOLLOWING,
      ).toBeTruthy()
      wrapper.unmount()
    }
  })

  it('never skips a heading level', async () => {
    const wrapper = await mountHome()
    const levels = wrapper.findAll('h1, h2, h3, h4').map((h) => Number(h.element.tagName[1]))
    levels.reduce((previous, level) => {
      expect(level).toBeLessThanOrEqual(previous + 1)
      return level
    }, 0)
    wrapper.unmount()
  })

  it('offers sign-up and sign-in once signed out is certain, and holds their place before', async () => {
    const guest = await mountHome()
    const hero = guest.find('section')
    expect(hero.findAll('a').map((a) => a.attributes('href'))).toEqual(['/register', '/login'])
    guest.unmount()

    const waiting = await mountHome('unresolved')
    expect(waiting.find('section').findAll('a')).toHaveLength(0)
    expect(waiting.find('section [data-slot="skeleton"]').exists()).toBe(true)
    expect(waiting.findAll('a[href^="/register"], a[href^="/login"]')).toHaveLength(0)
    waiting.unmount()
  })
})

describe('HomeLanding live panels', () => {
  it('tells a young price history from a week in which nothing moved', async () => {
    mocks.getMarketTrends.mockResolvedValue(trends([], [], null))
    const young = panel(await mountHome(), 'Biggest price movers')
    expect(young.text()).toContain('Not enough price history for this window yet.')
    expect(young.text()).not.toContain('No price has moved')
    mocks.getMarketTrends.mockResolvedValue(trends([], []))
    const still = panel(await mountHome(), 'Biggest price movers')
    expect(still.text()).toContain('No price has moved in the last 7 days.')
    expect(still.text()).not.toContain('Not enough price history')
  })

  it('shows the market’s movers, four a side, and links the trends page', async () => {
    mocks.getMarketTrends.mockResolvedValue(
      trends(
        [1, 2, 3, 4, 5].map((n) => mover(`up${n}`, '4.00')),
        [mover('down', '-3.00')],
      ),
    )
    const wrapper = await mountHome()
    const movers = panel(wrapper, 'Biggest price movers')
    expect(movers.text()).toContain('Card up4')
    expect(movers.text()).not.toContain('Card up5')
    expect(movers.text()).toContain('Card down')
    expect(movers.find('a[href="/trends/mtg"]').exists()).toBe(true)
    wrapper.unmount()
  })

  it('says so when there is nothing to show yet', async () => {
    mocks.getMarketTrends.mockResolvedValue(trends([], []))
    mocks.listSets.mockResolvedValue({ data: [] })
    const wrapper = await mountHome()
    expect(panel(wrapper, 'Biggest price movers').text()).toContain('No price has moved')
    expect(panel(wrapper, 'Newest sets').text()).toContain('No sets in the catalog yet')
    expect(panel(wrapper, 'Upcoming releases').text()).toContain('Nothing with a release date')
    wrapper.unmount()
  })

  it('fails one panel at a time, and retries', async () => {
    mocks.getMarketTrends.mockRejectedValueOnce(new Error('down'))
    const wrapper = await mountHome()
    const movers = panel(wrapper, 'Biggest price movers')
    expect(movers.text()).toContain("Couldn't load price movers.")
    expect(panel(wrapper, 'Newest sets').text()).toContain('Set one')

    await movers.find('button').trigger('click')
    await flushPromises()
    expect(panel(wrapper, 'Biggest price movers').text()).toContain('Card up')
    wrapper.unmount()
  })

  it('shows the same panels waiting while the registry loads, and offers a retry if it fails', async () => {
    mocks.listGames.mockReturnValue(new Promise(() => {}))
    const waiting = await mountHome()
    for (const title of ['Biggest price movers', 'Upcoming releases', 'Newest sets']) {
      expect(panel(waiting, title).find('[role="status"]').exists(), `${title}`).toBe(true)
    }
    waiting.unmount()

    mocks.listGames.mockRejectedValue(new Error('down'))
    const failed = await mountHome()
    expect(failed.find('[role="alert"] button').text()).toBe('Try again')
    expect(failed.findAll('article').length).toBeGreaterThan(0)
    failed.unmount()
  })
})

describe('HomeLanding feature tiles', () => {
  it('links each tile on, sending a guest to sign up only where the page needs an account', async () => {
    const wrapper = await mountHome()
    const links = wrapper
      .findAll('article')
      .map((t) => [t.find('h3').text(), t.findAll('a').map((a) => a.attributes('href'))])
    expect(links).toEqual([
      ["Your collection's value", ['/collection']],
      ['Card scanner', ['/register?redirect=/scan']],
      ['Decks', ['/decks']],
      ['Life counter', ['/tools']],
      ['Price alerts', ['/register?redirect=/alerts']],
    ])
    wrapper.unmount()
  })

  it('holds the sign-up links’ place while the session is unresolved', async () => {
    const wrapper = await mountHome('unresolved')
    for (const title of ['Card scanner', 'Price alerts']) {
      expect(tile(wrapper, title).find('a').exists(), `${title}`).toBe(false)
      expect(tile(wrapper, title).find('[data-slot="skeleton"]').exists(), `${title}`).toBe(true)
    }
    wrapper.unmount()
  })

  it('keeps every preview decorative and never opens a camera', async () => {
    const getUserMedia = vi.fn<() => Promise<MediaStream>>()
    vi.stubGlobal('navigator', { ...navigator, mediaDevices: { getUserMedia } })
    mocks.getConfig.mockResolvedValue(config({ mcp_enabled: true }))
    const wrapper = await mountHome()
    const tiles = wrapper.findAll('article')
    expect(tiles).toHaveLength(6)
    for (const t of tiles) {
      expect(demo(t).text(), `${t.find('h3').text()}`).not.toBe('')
      expect(demo(t).find(INTERACTIVE).exists(), `${t.find('h3').text()}`).toBe(false)
    }
    expect(tile(wrapper, 'Card scanner').text()).toContain(
      'Photos are processed locally and never uploaded',
    )
    expect(wrapper.text()).toContain('sample data')
    expect(getUserMedia).not.toHaveBeenCalled()
    wrapper.unmount()
  })
})

// The remote MCP endpoint is opt-in per deployment: its tile renders only when GET /api/config
// says `mcp_enabled`.
describe('HomeLanding AI-assistant (MCP) tile', () => {
  const TITLE = 'Add cards by voice'
  const hasTile = (wrapper: VueWrapper) => !!byHeading(wrapper, 'article', TITLE)

  it('is absent with MCP off, on an older config without the field, and when the read fails', async () => {
    const legacy: Partial<PublicConfig> = config()
    delete legacy.mcp_enabled
    for (const answer of [
      () => mocks.getConfig.mockResolvedValue(config()),
      () => mocks.getConfig.mockResolvedValue(legacy),
      () => mocks.getConfig.mockRejectedValue(new Error('down')),
    ]) {
      answer()
      const wrapper = await mountHome()
      expect(mocks.getConfig).toHaveBeenCalled()
      expect(hasTile(wrapper)).toBe(false)
      expect(wrapper.text()).not.toContain('MCP')
      wrapper.unmount()
    }
  })

  it('opens the section on a row of its own, and says the assistant asks before every change', async () => {
    mocks.getConfig.mockResolvedValue(config({ mcp_enabled: true }))
    const wrapper = await mountHome()
    expect(wrapper.find('article h3').text()).toBe(TITLE)
    const assistant = tile(wrapper, TITLE)
    // A full row at both grid sizes, so the tiles after it fill theirs with or without it.
    expect(assistant.classes()).toEqual(expect.arrayContaining(['md:col-span-2', 'xl:col-span-12']))
    // Listening is the assistant app's, not ours.
    expect(assistant.text()).toContain('in an AI assistant app with voice')
    expect(assistant.text()).toContain('MCP (Model Context Protocol)')
    expect(assistant.text()).toContain(
      'is told to show you exactly what will change and wait for your yes before every ' +
        'change to your collection, wish list, decks, sharing or price alerts.',
    )
    // The mock chat keeps to that script.
    const chat = demo(assistant).text()
    const steps = [
      ASSISTANT_ADD_EXAMPLE,
      'C21 · #263',
      'CMR · #297',
      'Add these to your collection?',
      'Yes, add them.',
      'You now have:',
    ].map((step) => chat.indexOf(step))
    expect(steps).not.toContain(-1)
    expect(steps).toEqual([...steps].sort((a, b) => a - b))
    wrapper.unmount()
  })

  it('sends a guest to sign up and back to the connected-apps card, once signed out is certain', async () => {
    mocks.getConfig.mockResolvedValue(config({ mcp_enabled: true }))
    const wrapper = await mountHome()
    const href = tile(wrapper, TITLE).find('a').attributes('href') ?? ''
    expect(href.startsWith('/register?')).toBe(true)
    expect(new URLSearchParams(href.split('?')[1]).get('redirect')).toBe(
      '/integrations#connected-apps',
    )
    wrapper.unmount()

    const waiting = await mountHome('unresolved')
    expect(tile(waiting, TITLE).find('a').exists()).toBe(false)
    waiting.unmount()
  })
})
