import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'

const open = vi.hoisted(() => vi.fn<(options: { url: string }) => Promise<void>>())
vi.mock('@capacitor/browser', () => ({ Browser: { open } }))

import { setPublicSiteUrl } from '@/lib/siteUrl'
import { classifyLink, installLinkHandling } from '../links'
import { installAppRoutes } from '../routes'

describe.each(['https://localhost/cards', 'capacitor://localhost/cards'])(
  'classifyLink from %s',
  (appUrl) => {
    const classify = (href: string, newTab = false) =>
      classifyLink(href, { newTab, appUrl, siteOrigin: 'https://site.example' })

    it('opens other sites in the browser, new tab or not', () => {
      const url = 'https://www.tcgplayer.com/product/1'
      expect(classify(url)).toEqual({ kind: 'browser', url })
      expect(classify(url, true)).toEqual({ kind: 'browser', url })
      expect(classify('https://site.example.evil.com/x').kind).toBe('browser')
    })

    it('leaves in-app links to the router, unless they ask for a new tab', () => {
      expect(classify('/terms')).toEqual({ kind: 'default' })
      expect(classify('/terms?a=1#b', true)).toEqual({ kind: 'route', path: '/terms?a=1#b' })
    })

    it('keeps links to our own site in the app', () => {
      expect(classify('https://site.example/decks/mtg/3')).toEqual({
        kind: 'route',
        path: '/decks/mtg/3',
      })
    })

    it('opens pages that need a browser on the site', () => {
      for (const path of ['/docs', '/docs/', '/api/openapi.json', '/oauth/authorize?a=1']) {
        expect(classify(path)).toEqual({ kind: 'browser', url: `https://site.example${path}` })
      }
      expect(classify('/documents').kind).toBe('default')
    })

    it('leaves other schemes to the OS', () => {
      for (const href of ['mailto:a@b.c', 'tel:1', 'blob:https://localhost/1', 'http://']) {
        expect(classify(href)).toEqual({ kind: 'default' })
      }
    })
  },
)

function makeRouter() {
  const component = { template: '<div />' }
  return createRouter({
    history: createMemoryHistory(),
    routes: ['/', '/docs', '/terms', '/verify-email', '/login', '/register'].map((path) => ({
      path,
      name: path.slice(1) || 'home',
      component,
    })),
  })
}

describe('installed handlers', () => {
  beforeEach(() => {
    open.mockReset().mockResolvedValue(undefined)
    setPublicSiteUrl('https://site.example')
  })

  it('follows clicks and window.open, but not a click already handled', () => {
    const router = makeRouter()
    const push = vi.spyOn(router, 'push').mockResolvedValue(undefined)
    installLinkHandling(router)
    document.body.innerHTML = `
      <a id="out" href="https://other.example/a" target="_blank"><b>x</b></a>
      <a id="tab" href="/terms" target="_blank">x</a>`

    const click = () => new MouseEvent('click', { bubbles: true, cancelable: true })
    const out = click()
    document.querySelector('#out b')!.dispatchEvent(out)
    expect(out.defaultPrevented).toBe(true)
    expect(open).toHaveBeenLastCalledWith({ url: 'https://other.example/a' })

    document.querySelector('#tab')!.dispatchEvent(click())
    expect(push).toHaveBeenCalledWith('/terms')

    const handled = click()
    handled.preventDefault()
    document.querySelector('#out')!.dispatchEvent(handled)
    expect(open).toHaveBeenCalledTimes(1)

    expect(window.open('https://other.example/b')).toBeNull()
    expect(open).toHaveBeenLastCalledWith({ url: 'https://other.example/b' })
  })

  it('sends browser-only routes to the site and sign-up to the app’s sign-in', async () => {
    const router = makeRouter()
    installAppRoutes(router)
    await router.push('/')
    await router.push('/verify-email?token=t')
    expect(open).toHaveBeenLastCalledWith({ url: 'https://site.example/verify-email?token=t' })
    expect(router.currentRoute.value.path).toBe('/')

    const register = router.resolve({ path: '/register', query: { redirect: '/scan' } })
    const redirect = register.matched[0]!.redirect as (to: unknown) => unknown
    expect(redirect(register)).toEqual({
      name: 'login',
      query: { redirect: '/scan', register: '1' },
    })
    expect(router.getRoutes().filter((route) => route.path === '/login')).toHaveLength(1)
  })
})
