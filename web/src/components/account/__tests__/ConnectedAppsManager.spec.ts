import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiError } from '@/lib/api'
import type { OAuthGrantInfo, OAuthGrantList, PublicConfig } from '@/lib/api/generated'

const mocks = vi.hoisted(() => ({
  list: vi.fn<(token: string) => Promise<OAuthGrantList>>(),
  revoke: vi.fn<(token: string, id: number) => Promise<void>>(),
  publicConfig: vi.fn<() => Promise<PublicConfig>>(),
}))

function config(mcpEnabled: boolean): PublicConfig {
  return {
    maintenance_mode: false,
    turnstile_site_key: null,
    signups_enabled: true,
    signups_disabled_message: null,
    alerts_email_enabled: false,
    mcp_enabled: mcpEnabled,
    mcp_url: mcpEnabled ? 'https://cards.example/api/mcp' : null,
  }
}

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  listOAuthGrants: mocks.list,
  revokeOAuthGrant: mocks.revoke,
}))
vi.mock('@/lib/config', () => ({ publicConfig: mocks.publicConfig }))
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

async function mountManager() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(ConnectedAppsManager, {
    global: {
      plugins: [[VueQueryPlugin, { queryClient }]],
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
  mocks.publicConfig.mockReset().mockResolvedValue(config(true))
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
    mocks.publicConfig.mockResolvedValue(config(false))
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
    let resolve!: (value: PublicConfig) => void
    mocks.publicConfig.mockReturnValue(new Promise((r) => (resolve = r)))
    mocks.list.mockResolvedValue({ data: [] })
    const wrapper = await mountManager()
    expect(wrapper.find('[data-test="connected-apps"]').exists()).toBe(true)
    expect(wrapper.find('[data-test="mcp-url"]').exists()).toBe(false)

    resolve(config(true))
    await flushPromises()
    expect(wrapper.find('[data-test="mcp-url"]').exists()).toBe(true)
  })

  it('keeps the MCP block hidden when the config fetch fails', async () => {
    mocks.publicConfig.mockRejectedValue(new Error('offline'))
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
})
