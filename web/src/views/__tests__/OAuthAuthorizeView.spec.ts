import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiError } from '@/lib/api'
import type {
  OAuthAuthorizeParams,
  OAuthAuthorizePreview,
  OAuthAuthorizeRequest,
  OAuthAuthorizeResponse,
} from '@/lib/api/generated'

// The consent page's contract (docs/invariants.md § "OAuth authorization server"): it never
// decides by itself, never redirects on a 400, only ever leaves for an http(s) URL the
// server returned, and sends at most one decision. The API and the one navigation seam are
// mocked; the composable, the query cache and the view are real.

const mocks = vi.hoisted(() => ({
  preview: vi.fn<(token: string, params: OAuthAuthorizeParams) => Promise<OAuthAuthorizePreview>>(),
  decide: vi.fn<(token: string, body: OAuthAuthorizeRequest) => Promise<OAuthAuthorizeResponse>>(),
  leaveSite: vi.fn<(url: string) => void>(),
}))

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  previewOAuthAuthorize: mocks.preview,
  decideOAuthAuthorize: mocks.decide,
}))
vi.mock('@/lib/externalNavigation', () => ({ leaveSite: mocks.leaveSite }))
vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({
    isAuthenticated: true,
    user: { email: 'collector@example.com' },
    authFetch: <T>(fn: (token: string) => Promise<T>) => fn('session-token'),
  }),
}))

import OAuthAuthorizeView from '../OAuthAuthorizeView.vue'

const QUERY = {
  client_id: 'tcgc_abc',
  redirect_uri: 'https://claude.ai/api/mcp/auth_callback',
  response_type: 'code',
  scope: 'read write',
  state: 'xyz',
  code_challenge: 'E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM',
  code_challenge_method: 'S256',
  resource: 'https://tcglense.com/api/mcp',
}

function consent(over: Partial<Extract<OAuthAuthorizePreview, { kind: 'consent' }>> = {}) {
  return {
    kind: 'consent' as const,
    client: { name: 'Claude', redirect_host: 'claude.ai', loopback: false },
    scopes: ['read', 'write'],
    resource: 'https://tcglense.com/api/mcp',
    resource_kind: 'mcp' as const,
    ...over,
  }
}

async function mountView(query: Record<string, string> = QUERY) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div />' } },
      { path: '/profile', component: { template: '<div />' } },
      { path: '/oauth/authorize', component: OAuthAuthorizeView },
    ],
  })
  await router.push({ path: '/oauth/authorize', query })
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(OAuthAuthorizeView, {
    global: { plugins: [router, [VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return wrapper
}

const approveBtn = (w: Awaited<ReturnType<typeof mountView>>) => w.find('[data-test="approve"]')
const denyBtn = (w: Awaited<ReturnType<typeof mountView>>) => w.find('[data-test="deny"]')

beforeEach(() => {
  mocks.preview.mockReset()
  mocks.decide.mockReset()
  mocks.leaveSite.mockReset()
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('OAuthAuthorizeView', () => {
  it('relays the raw query and shows the consent card without deciding anything', async () => {
    mocks.preview.mockResolvedValue(consent())
    const wrapper = await mountView()

    expect(mocks.preview).toHaveBeenCalledWith('session-token', QUERY)
    const text = wrapper.text()
    expect(text).toContain('Connect an app to TCGLense')
    expect(text).toContain('“Claude”')
    expect(text).toContain('name provided by the app, not verified')
    expect(text).toContain('claude.ai')
    expect(text).toContain('collector@example.com')
    expect(wrapper.find('[data-test="resource-kind"]').text()).toBe(
      'It will connect as an AI assistant (MCP).',
    )
    expect(text).toContain('View your collection and wish list, and search the card catalog.')
    expect(text).toContain('Add and remove cards in your collection and wish list.')
    // An assistant's levels are one line each — no lists.
    expect(wrapper.findAll('li')).toHaveLength(0)
    expect(text).toContain('Allow changes')
    expect(text).toContain('Read-only')
    expect(approveBtn(wrapper).exists()).toBe(true)
    expect(denyBtn(wrapper).exists()).toBe(true)
    // Never auto-approves (nor auto-denies).
    expect(mocks.decide).not.toHaveBeenCalled()
    expect(mocks.leaveSite).not.toHaveBeenCalled()
    // The default-checked option is the full request.
    const checked = wrapper.find<HTMLInputElement>('input[type="radio"]:checked')
    expect(checked.element.value).toBe('read write')
  })

  it('says an API-resource app will use the TCGLense API, with the wider access wording', async () => {
    mocks.preview.mockResolvedValue(
      consent({
        client: { name: 'TCGLense CLI', redirect_host: '127.0.0.1:53682', loopback: true },
        resource: 'https://tcglense.com/api',
        resource_kind: 'api',
      }),
    )
    const wrapper = await mountView({ ...QUERY, resource: 'https://tcglense.com/api' })
    expect(wrapper.find('[data-test="resource-kind"]').text()).toBe(
      'It will use the TCGLense API on your behalf.',
    )
    const text = wrapper.text()
    expect(text).not.toContain('AI assistant')
    // The read level is granted either way and listed once; it names the email address.
    const read = wrapper.find('[data-test="access-read"]')
    expect(read.text()).toContain('View everything in your account and search the card catalog')
    expect(read.text()).toContain('Your email address, username and display settings')
    expect(read.findAll('li')).toHaveLength(4)
    // The write level lists the powers an API-key-equivalent token really has.
    const write = wrapper.find('[data-test="access-write"]')
    expect(write.text()).toContain('Import into your collection, or replace it entirely')
    expect(write.text()).toContain('Create, edit, copy and delete decks and deck folders')
    expect(write.text()).toContain('Change your username and display settings')
    expect(write.text()).toContain('Make your collection, wish list or decks public')
    expect(write.text()).toContain('It can view, but not change anything.')
    expect(mocks.decide).not.toHaveBeenCalled()
  })

  it('renders an untrusted app name as text, never markup', async () => {
    mocks.preview.mockResolvedValue(
      consent({
        client: { name: '<img src=x onerror=alert(1)>', redirect_host: 'x.io', loopback: false },
      }),
    )
    const wrapper = await mountView()
    expect(wrapper.find('img').exists()).toBe(false)
    expect(wrapper.text()).toContain('<img src=x onerror=alert(1)>')
  })

  it('describes a loopback app as running on this device and offers no write choice for read', async () => {
    mocks.preview.mockResolvedValue(
      consent({
        client: { name: null, redirect_host: '127.0.0.1:43123', loopback: true },
        scopes: ['read'],
      }),
    )
    const wrapper = await mountView()
    const text = wrapper.text()
    expect(text).toContain("An app that didn't give its name")
    expect(text).toContain('127.0.0.1:43123')
    expect(text).toContain('An app running on this device')
    expect(wrapper.find('input[type="radio"]').exists()).toBe(false)

    mocks.decide.mockResolvedValue({ redirect_to: 'http://127.0.0.1:43123/cb?code=c' })
    await approveBtn(wrapper).trigger('click')
    await flushPromises()
    // A read-only request sends no downgrade at all.
    expect(mocks.decide.mock.calls[0]?.[1]).toEqual({ ...QUERY, decision: 'approve' })
    expect(mocks.leaveSite).toHaveBeenCalledWith('http://127.0.0.1:43123/cb?code=c')
  })

  it('approves with the full scope by default and leaves for the returned URL', async () => {
    mocks.preview.mockResolvedValue(consent())
    mocks.decide.mockResolvedValue({ redirect_to: 'https://claude.ai/cb?code=abc&state=xyz' })
    const wrapper = await mountView()

    await approveBtn(wrapper).trigger('click')
    await flushPromises()

    expect(mocks.decide).toHaveBeenCalledWith('session-token', {
      ...QUERY,
      decision: 'approve',
      granted_scope: 'read write',
    })
    expect(mocks.leaveSite).toHaveBeenCalledWith('https://claude.ai/cb?code=abc&state=xyz')
    expect(wrapper.text()).toContain('Returning to the app')
  })

  it('approves read-only when the user narrows a write request', async () => {
    mocks.preview.mockResolvedValue(consent())
    mocks.decide.mockResolvedValue({ redirect_to: 'https://claude.ai/cb?code=abc' })
    const wrapper = await mountView()

    await wrapper.find('input[type="radio"][value="read"]').setValue(true)
    await approveBtn(wrapper).trigger('click')
    await flushPromises()

    expect(mocks.decide.mock.calls[0]?.[1]).toEqual({
      ...QUERY,
      decision: 'approve',
      granted_scope: 'read',
    })
  })

  it('denies without a scope and leaves for the error redirect', async () => {
    mocks.preview.mockResolvedValue(consent())
    mocks.decide.mockResolvedValue({ redirect_to: 'https://claude.ai/cb?error=access_denied' })
    const wrapper = await mountView()

    await denyBtn(wrapper).trigger('click')
    await flushPromises()

    expect(mocks.decide.mock.calls[0]?.[1]).toEqual({ ...QUERY, decision: 'deny' })
    expect(mocks.leaveSite).toHaveBeenCalledWith('https://claude.ai/cb?error=access_denied')
  })

  it('sends one decision for a double click, and disables both buttons meanwhile', async () => {
    mocks.preview.mockResolvedValue(consent())
    let resolve!: (r: OAuthAuthorizeResponse) => void
    mocks.decide.mockReturnValue(new Promise((r) => (resolve = r)))
    const wrapper = await mountView()

    await approveBtn(wrapper).trigger('click')
    await approveBtn(wrapper).trigger('click')
    await denyBtn(wrapper).trigger('click')
    expect(approveBtn(wrapper).attributes('disabled')).toBeDefined()
    expect(denyBtn(wrapper).attributes('disabled')).toBeDefined()

    resolve({ redirect_to: 'https://claude.ai/cb?code=abc' })
    await flushPromises()
    expect(mocks.decide).toHaveBeenCalledTimes(1)
    expect(mocks.leaveSite).toHaveBeenCalledTimes(1)
  })

  it('follows a preview redirect (an error for the app) immediately', async () => {
    mocks.preview.mockResolvedValue({
      kind: 'redirect',
      redirect_to: 'https://claude.ai/cb?error=invalid_scope&state=xyz',
    })
    const wrapper = await mountView()
    expect(mocks.leaveSite).toHaveBeenCalledWith(
      'https://claude.ai/cb?error=invalid_scope&state=xyz',
    )
    expect(wrapper.text()).toContain('Returning to the app')
  })

  it('refuses to follow a non-http(s) redirect from the server', async () => {
    mocks.preview.mockResolvedValue({ kind: 'redirect', redirect_to: 'javascript:alert(1)' })
    const wrapper = await mountView()
    expect(mocks.leaveSite).not.toHaveBeenCalled()
    expect(wrapper.text()).toContain('Invalid connection link')
  })

  it('refuses a non-http(s) decision redirect too', async () => {
    mocks.preview.mockResolvedValue(consent())
    mocks.decide.mockResolvedValue({ redirect_to: 'data:text/html,hi' })
    const wrapper = await mountView()
    await approveBtn(wrapper).trigger('click')
    await flushPromises()
    expect(mocks.leaveSite).not.toHaveBeenCalled()
    expect(wrapper.text()).toContain('Invalid connection link')
  })

  it('shows a 400 as an invalid link with the server message — no redirect, no buttons', async () => {
    mocks.preview.mockRejectedValue(new ApiError('redirect_uri is not registered', 400))
    const wrapper = await mountView()
    const text = wrapper.text()
    expect(text).toContain('Invalid connection link')
    expect(text).toContain('redirect_uri is not registered')
    expect(text).toContain('nothing was shared')
    expect(mocks.leaveSite).not.toHaveBeenCalled()
    expect(wrapper.findAll('button')).toHaveLength(0)
    expect(wrapper.find('a[href="/"]').exists()).toBe(true)
  })

  it('says the feature is off on a 404', async () => {
    mocks.preview.mockRejectedValue(new ApiError('Not Found', 404))
    const wrapper = await mountView()
    expect(wrapper.text()).toContain("Connecting apps isn't enabled on this site.")
    expect(wrapper.findAll('button')).toHaveLength(0)
    expect(mocks.leaveSite).not.toHaveBeenCalled()
  })

  it('offers a retry on a server error', async () => {
    mocks.preview.mockRejectedValueOnce(new ApiError('boom', 503))
    const wrapper = await mountView()
    expect(wrapper.text()).toContain('Something went wrong')

    mocks.preview.mockResolvedValueOnce(consent())
    await wrapper.find('button').trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('Connect an app to TCGLense')
    expect(approveBtn(wrapper).exists()).toBe(true)
  })

  it('turns a decision-time 400 into the invalid-link page, and keeps buttons on a 5xx', async () => {
    mocks.preview.mockResolvedValue(consent())
    mocks.decide.mockRejectedValueOnce(new ApiError('boom', 500))
    const wrapper = await mountView()

    await approveBtn(wrapper).trigger('click')
    await flushPromises()
    expect(wrapper.find('[role="alert"]').text()).toContain('Please try again')
    expect(approveBtn(wrapper).attributes('disabled')).toBeUndefined()

    mocks.decide.mockRejectedValueOnce(new ApiError('unknown client', 400))
    await approveBtn(wrapper).trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('Invalid connection link')
    expect(wrapper.text()).toContain('unknown client')
    expect(mocks.leaveSite).not.toHaveBeenCalled()
  })
})
