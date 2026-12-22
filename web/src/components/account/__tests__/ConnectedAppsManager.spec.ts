import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import { ApiError } from '@/lib/api'
import type { OAuthGrantInfo, OAuthGrantList, PublicConfig } from '@/lib/api/generated'

const mocks = vi.hoisted(() => ({
  list: vi.fn<(token: string) => Promise<OAuthGrantList>>(),
  revoke: vi.fn<(token: string, id: number) => Promise<void>>(),
  getConfig: vi.fn<() => Promise<PublicConfig>>(),
}))

function config(mcpEnabled: boolean, over: Partial<PublicConfig> = {}): PublicConfig {
  return {
    maintenance_mode: false,
    turnstile_site_key: null,
    public_site_url: null,
    min_app_version: null,
    app_auth_redirect_uris: [],
    signups_enabled: true,
    signups_disabled_message: null,
    alerts_email_enabled: false,
    oauth_enabled: true,
    mcp_enabled: mcpEnabled,
    mcp_url: mcpEnabled ? 'https://cards.example/api/mcp' : null,
    printers_enabled: false,
    life_devices_enabled: false,
    card_displays_enabled: false,
    life_voice_print_enabled: false,
    ...over,
  }
}

/** A promise the test settles by hand, to hold a request in flight. */
function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  listOAuthGrants: mocks.list,
  revokeOAuthGrant: mocks.revoke,
  // The card reads GET /api/config through the shared `['public-config']` query.
  getConfig: mocks.getConfig,
}))
vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({
    isAuthenticated: true,
    authFetch: <T>(fn: (token: string) => Promise<T>) => fn('session-token'),
  }),
}))

import ConnectedAppsManager from '../ConnectedAppsManager.vue'

// The dialog renders through a portal in the real app; stub it down to its slot so the
// confirmation is in the wrapper (mirrors QuickAddPrintDialog.spec).
const DialogRootStub = {
  props: ['open'],
  emits: ['update:open'],
  template: '<div v-if="open" class="dialog"><slot /></div>',
}
const PassThrough = { template: '<div><slot /></div>' }

function grant(over: Partial<OAuthGrantInfo> = {}): OAuthGrantInfo {
  return {
    id: 1,
    client_name: 'Claude',
    redirect_host: 'claude.ai',
    scope: 'read write',
    resource_kind: 'mcp',
    created_at: '2026-11-02T10:00:00Z',
    last_used_at: '2026-11-30T10:00:00Z',
    ...over,
  }
}

let queryClient: QueryClient

async function mountManager(path = '/integrations') {
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/integrations', component: { template: '<div />' } }],
  })
  await router.push(path)
  const wrapper = mount(ConnectedAppsManager, {
    global: {
      plugins: [[VueQueryPlugin, { queryClient }], router],
      stubs: {
        Dialog: DialogRootStub,
        DialogContent: PassThrough,
        DialogTitle: PassThrough,
        DialogDescription: PassThrough,
        DialogClose: PassThrough,
        StaleNotice: true,
      },
    },
  })
  await flushPromises()
  return wrapper
}

beforeEach(() => {
  mocks.list.mockReset()
  mocks.revoke.mockReset()
  mocks.getConfig.mockReset().mockResolvedValue(config(true))
  // jsdom has no layout, so no scrollIntoView: stub it to observe the deep-link landing.
  Element.prototype.scrollIntoView = vi.fn<Element['scrollIntoView']>()
})

afterEach(() => {
  delete (Element.prototype as Partial<Element>).scrollIntoView
})

describe('ConnectedAppsManager', () => {
  it('lists each approved app with its host, access level and usage', async () => {
    mocks.list.mockResolvedValue({
      data: [
        grant(),
        grant({
          id: 2,
          client_name: null,
          redirect_host: '127.0.0.1:43123',
          scope: 'read',
          resource_kind: 'api',
          last_used_at: null,
        }),
      ],
    })
    const wrapper = await mountManager()
    const rows = wrapper.findAll('li')
    expect(rows).toHaveLength(2)

    expect(rows[0]?.text()).toContain('Claude')
    expect(rows[0]?.text()).toContain('claude.ai')
    expect(rows[0]?.text()).toContain('Read and modify')
    expect(rows[0]?.text()).toContain('Last used')
    expect(rows[0]?.find('[data-test="resource-kind"]').text()).toBe('Assistant (MCP)')

    expect(rows[1]?.text()).toContain('Unnamed app')
    expect(rows[1]?.text()).toContain('127.0.0.1:43123')
    expect(rows[1]?.text()).toContain('Read-only')
    expect(rows[1]?.text()).toContain('Never used')
    expect(rows[1]?.find('[data-test="resource-kind"]').text()).toBe('API app')

    // How to connect: the command-line client, and — with MCP on — this site's MCP endpoint.
    expect(wrapper.text()).toContain('after tcglense login.')
    expect(wrapper.text()).not.toContain('--oauth')
    expect(wrapper.find('[data-test="mcp-instructions"]').text()).toContain(
      'add this URL as a custom connector in Claude or ChatGPT',
    )
    // The server's canonical URL, not one composed from the page's own origin.
    expect(wrapper.find('[data-test="mcp-url"]').text()).toContain('https://cards.example/api/mcp')
    expect(wrapper.find('[data-test="mcp-url"]').text()).not.toContain(window.location.origin)
    expect(wrapper.text()).not.toContain('If this site')
  })

  it('shows the empty state', async () => {
    mocks.list.mockResolvedValue({ data: [] })
    const wrapper = await mountManager()
    expect(wrapper.text()).toContain('No apps connected yet.')
    expect(wrapper.text()).toContain('/api/mcp')
  })

  it('hides the MCP URL and connector instructions when MCP is off', async () => {
    mocks.getConfig.mockResolvedValue(config(false))
    mocks.list.mockResolvedValue({ data: [grant({ resource_kind: 'api' })] })
    const wrapper = await mountManager()
    expect(wrapper.find('[data-test="connected-apps"]').exists()).toBe(true)
    expect(wrapper.text()).toContain('after tcglense login.')
    expect(wrapper.text()).not.toContain('--oauth')
    expect(wrapper.find('[data-test="mcp-instructions"]').exists()).toBe(false)
    expect(wrapper.find('[data-test="mcp-url"]').exists()).toBe(false)
    expect(wrapper.text()).not.toContain('/api/mcp')
  })

  it('does not flash the MCP block while the config is loading', async () => {
    const pending = deferred<PublicConfig>()
    mocks.getConfig.mockReturnValue(pending.promise)
    mocks.list.mockResolvedValue({ data: [] })
    const wrapper = await mountManager()
    expect(wrapper.find('[data-test="connected-apps"]').exists()).toBe(true)
    expect(wrapper.find('[data-test="mcp-url"]').exists()).toBe(false)

    pending.resolve(config(true))
    await flushPromises()
    expect(wrapper.find('[data-test="mcp-url"]').exists()).toBe(true)
  })

  it('keeps the MCP block hidden when the config fetch fails', async () => {
    mocks.getConfig.mockRejectedValue(new Error('offline'))
    mocks.list.mockResolvedValue({ data: [] })
    const wrapper = await mountManager()
    expect(wrapper.text()).toContain('No apps connected yet.')
    expect(wrapper.find('[data-test="mcp-url"]').exists()).toBe(false)
  })

  it('renders nothing at all when the feature is disabled (404)', async () => {
    mocks.list.mockRejectedValue(new ApiError('Not Found', 404))
    const wrapper = await mountManager()
    expect(wrapper.find('[data-test="connected-apps"]').exists()).toBe(false)
    expect(wrapper.text()).toBe('')
  })

  describe('while the list is loading', () => {
    it('shows the card at once with a loading line when the config says OAuth is on', async () => {
      const pending = deferred<OAuthGrantList>()
      mocks.list.mockReturnValue(pending.promise)
      const wrapper = await mountManager()
      expect(wrapper.find('[data-test="connected-apps"]').exists()).toBe(true)
      expect(wrapper.find('[data-test="connected-apps-loading"]').text()).toBe(
        'Loading connected apps…',
      )
      expect(wrapper.text()).not.toContain('No apps connected yet.')
      expect(wrapper.find('[data-test="mcp-url"]').exists()).toBe(true)

      pending.resolve({ data: [grant()] })
      await flushPromises()
      expect(wrapper.find('[data-test="connected-apps-loading"]').exists()).toBe(false)
      expect(wrapper.findAll('li')).toHaveLength(1)
    })

    it.each([
      ['says OAuth is off', () => Promise.resolve(config(false, { oauth_enabled: false }))],
      [
        'is an older one without the field',
        () => {
          const legacy: Partial<PublicConfig> = config(false)
          delete legacy.oauth_enabled
          return Promise.resolve(legacy as PublicConfig)
        },
      ],
      ['has not answered', () => new Promise<PublicConfig>(() => {})],
      ['failed', () => Promise.reject(new Error('offline'))],
    ])('renders nothing when the config %s', async (_, getConfig) => {
      mocks.getConfig.mockImplementation(getConfig)
      const pending = deferred<OAuthGrantList>()
      mocks.list.mockReturnValue(pending.promise)
      const wrapper = await mountManager()
      expect(wrapper.find('[data-test="connected-apps"]').exists()).toBe(false)
      expect(wrapper.text()).toBe('')

      // Still today's behaviour once the list answers: the card appears then.
      pending.resolve({ data: [] })
      await flushPromises()
      expect(wrapper.text()).toContain('No apps connected yet.')
    })

    it('drops the card when the list 404s even though the config said OAuth is on', async () => {
      const pending = deferred<OAuthGrantList>()
      mocks.list.mockReturnValue(pending.promise)
      const wrapper = await mountManager()
      expect(wrapper.find('[data-test="connected-apps-loading"]').exists()).toBe(true)

      pending.reject(new ApiError('Not Found', 404))
      await flushPromises()
      expect(wrapper.find('[data-test="connected-apps"]').exists()).toBe(false)
      expect(wrapper.text()).toBe('')
    })
  })

  it('shows a load error for anything other than a 404', async () => {
    mocks.list.mockRejectedValue(new ApiError('boom', 500))
    const wrapper = await mountManager()
    expect(wrapper.find('[role="alert"]').text()).toContain("Couldn't load your connected apps")
  })

  it('revokes after confirmation and refetches the list', async () => {
    mocks.list.mockResolvedValueOnce({ data: [grant()] })
    mocks.revoke.mockResolvedValue(undefined)
    const wrapper = await mountManager()

    const revoke = wrapper.findAll('button').find((b) => b.text() === 'Revoke')
    await revoke?.trigger('click')
    expect(mocks.revoke).not.toHaveBeenCalled()
    const dialog = wrapper.find('.dialog')
    expect(dialog.text()).toContain('“Claude” will immediately lose access')

    mocks.list.mockResolvedValueOnce({ data: [] })
    const confirm = dialog.findAll('button').find((b) => b.text().includes('Revoke access'))
    await confirm?.trigger('click')
    await flushPromises()

    expect(mocks.revoke).toHaveBeenCalledWith('session-token', 1)
    expect(mocks.list).toHaveBeenCalledTimes(2)
    expect(wrapper.find('.dialog').exists()).toBe(false)
    expect(wrapper.text()).toContain('No apps connected yet.')
  })

  it('isolates each self-reported app name in <bdi>, in the list and the revoke dialog', async () => {
    mocks.list.mockResolvedValueOnce({ data: [grant({ client_name: 'Evil\u202Eppa' })] })
    const wrapper = await mountManager()
    expect(wrapper.find('bdi').text()).toBe('Evil\u202Eppa')

    const revoke = wrapper.findAll('button').find((b) => b.text() === 'Revoke')
    await revoke?.trigger('click')
    expect(wrapper.find('.dialog bdi').text()).toBe('Evil\u202Eppa')
  })

  describe('the /integrations#connected-apps deep link', () => {
    function scrolled() {
      return vi.mocked(Element.prototype.scrollIntoView)
    }

    it('scrolls the card into view once it renders', async () => {
      mocks.list.mockResolvedValue({ data: [grant()] })
      const wrapper = await mountManager('/integrations#connected-apps')
      const card = wrapper.find('[data-test="connected-apps"]')
      expect(card.attributes('id')).toBe('connected-apps')
      expect(scrolled()).toHaveBeenCalledTimes(1)
      expect(scrolled()).toHaveBeenCalledWith({ block: 'start' })
      expect(scrolled().mock.contexts[0]).toBe(card.element)
    })

    it('waits for the list, not the loading line, before scrolling', async () => {
      const pending = deferred<OAuthGrantList>()
      mocks.list.mockReturnValue(pending.promise)
      const wrapper = await mountManager('/integrations#connected-apps')
      expect(wrapper.find('[data-test="connected-apps-loading"]').exists()).toBe(true)
      expect(scrolled()).not.toHaveBeenCalled()

      pending.resolve({ data: [grant()] })
      await flushPromises()
      expect(scrolled()).toHaveBeenCalledTimes(1)
      expect(scrolled().mock.contexts[0]).toBe(wrapper.find('[data-test="connected-apps"]').element)
    })

    it('does not scroll without the hash', async () => {
      mocks.list.mockResolvedValue({ data: [grant()] })
      const wrapper = await mountManager()
      expect(wrapper.find('[data-test="connected-apps"]').exists()).toBe(true)
      expect(scrolled()).not.toHaveBeenCalled()
    })

    it('does not scroll while hidden (feature off)', async () => {
      mocks.list.mockRejectedValue(new ApiError('Not Found', 404))
      await mountManager('/integrations#connected-apps')
      expect(scrolled()).not.toHaveBeenCalled()
    })

    it('does not scroll again after a refetch', async () => {
      mocks.list.mockResolvedValue({ data: [grant()] })
      const wrapper = await mountManager('/integrations#connected-apps')
      expect(scrolled()).toHaveBeenCalledTimes(1)

      mocks.list.mockResolvedValue({ data: [] })
      await queryClient.invalidateQueries()
      await flushPromises()
      expect(mocks.list).toHaveBeenCalledTimes(2)
      expect(wrapper.text()).toContain('No apps connected yet.')
      expect(scrolled()).toHaveBeenCalledTimes(1)
    })
  })
})
