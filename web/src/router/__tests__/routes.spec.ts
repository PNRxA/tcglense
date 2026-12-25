import { beforeEach, describe, expect, it, vi } from 'vitest'

// Importing the real router constructs it (and eager-imports HomeView) and registers the
// auth guard. Stub HomeView so the import stays light, and the auth store as a signed-in
// session so the guard lets an authed route through. `resolve()` is synchronous and does NOT
// run navigation guards, so those assertions probe only the route table, never the guard;
// the redirect test below navigates for real (stubbing the lazy views it lands on).
vi.mock('@/views/HomeView.vue', () => ({ default: { template: '<div />' } }))
vi.mock('@/views/ProfileView.vue', () => ({ default: { template: '<div />' } }))
vi.mock('@/views/IntegrationsView.vue', () => ({ default: { template: '<div />' } }))
vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({
    isAuthenticated: true,
    restoreRecoverable: false,
    tryRestore: () => Promise.resolve(),
  }),
}))

describe('router catch-all (404)', () => {
  it('resolves an unrouted path to the not-found route', async () => {
    const router = (await import('@/router')).default
    const resolved = router.resolve('/definitely/not/a/real/path')
    expect(resolved.name).toBe('not-found')
  })

  it('still resolves a real path to its own route, not the catch-all', async () => {
    const router = (await import('@/router')).default
    expect(router.resolve('/cards').name).toBe('cards')
    expect(router.resolve('/').name).toBe('home')
    // A known prefix with an unknown tail is a real parametric route (the view handles
    // the empty result), not a 404 — the catch-all only claims fully unrouted paths.
    expect(router.resolve('/cards/mtg/sets/zzz').name).toBe('set')
  })

  it('routes the play hub and a room code apart, statics first', async () => {
    const router = (await import('@/router')).default
    // The hub's own path must not be swallowed by the `:code` sibling — a static segment
    // outranks a param at the same depth, and this pins that ordering stays that way.
    expect(router.resolve('/tools/mtg/play').name).toBe('play-hub')
    expect(router.resolve('/tools/mtg/play/ABC234').name).toBe('play-room')
    // Neither page requires an account: a guest with an invite link is the point.
    const room = router.resolve('/tools/mtg/play/ABC234')
    expect(room.matched[room.matched.length - 1]?.meta.requiresAuth).toBeUndefined()
  })

  it('routes the league list and one league, both behind sign-in', async () => {
    const router = (await import('@/router')).default
    const list = router.resolve('/tools/mtg/leagues')
    const one = router.resolve('/tools/mtg/leagues/7')
    expect(list.name).toBe('leagues')
    expect(one.name).toBe('league')
    expect(one.params.leagueId).toBe('7')
    for (const resolved of [list, one]) {
      expect(resolved.matched[resolved.matched.length - 1]?.meta.requiresAuth).toBe(true)
    }
  })

  it('keeps every SPA path off the `/api` prefix the dev/preview proxy sends to the backend', async () => {
    const router = (await import('@/router')).default
    expect(router.getRoutes().filter((r) => r.path.startsWith('/api'))).toEqual([])
  })

  it('opens the card scanner to a signed-out visitor, who gets the page’s own prompt', async () => {
    const router = (await import('@/router')).default
    const resolved = router.resolve('/scan')

    expect(resolved.name).toBe('scan')
    expect(resolved.matched[resolved.matched.length - 1]?.meta.requiresAuth).toBeUndefined()
  })
})

describe('the API & apps page', () => {
  // A real navigation runs the router's scrollBehavior, and jsdom has no scrolling.
  beforeEach(() => {
    vi.spyOn(window, 'scrollTo').mockImplementation(() => {})
  })

  it('is its own authenticated route', async () => {
    const router = (await import('@/router')).default
    const resolved = router.resolve('/integrations')

    expect(resolved.name).toBe('integrations')
    expect(resolved.matched[resolved.matched.length - 1]?.meta.requiresAuth).toBe(true)
  })

  it('takes the old /profile#connected-apps link there, keeping the hash', async () => {
    const router = (await import('@/router')).default
    await router.push('/profile#connected-apps')

    expect(router.currentRoute.value.name).toBe('integrations')
    expect(router.currentRoute.value.fullPath).toBe('/integrations#connected-apps')
  })

  it('follows a hash change made while already on /profile there too', async () => {
    // A `beforeEnter` would miss this: the profile route record is already entered.
    const router = (await import('@/router')).default
    await router.push('/profile')
    expect(router.currentRoute.value.name).toBe('profile')

    await router.push('/profile#connected-apps')
    expect(router.currentRoute.value.name).toBe('integrations')
    expect(router.currentRoute.value.fullPath).toBe('/integrations#connected-apps')
  })

  it('leaves plain /profile (and any other hash) on the profile page', async () => {
    const router = (await import('@/router')).default
    await router.push('/profile')
    expect(router.currentRoute.value.name).toBe('profile')

    await router.push('/profile#elsewhere')
    expect(router.currentRoute.value.fullPath).toBe('/profile#elsewhere')
  })
})
