import type { Router } from 'vue-router'
import { siteOrigin } from '@/lib/siteUrl'
import { openInBrowser } from './browser'
import { isBrowserOnlyPath } from './links'

/**
 * Adjust the site's route table for the app, before its first navigation. No new paths, so the
 * server's `ROUTES` is untouched: `/login` gets the app's own screen, `/register` leads to it,
 * and the browser-only pages open on the site.
 */
export function installAppRoutes(router: Router): void {
  router.addRoute({
    path: '/login',
    name: 'login',
    component: () => import('./AppSignInView.vue'),
    meta: { requiresGuest: true, authFlow: true },
  })
  router.addRoute({
    path: '/register',
    name: 'register',
    redirect: (to) => ({ name: 'login', query: { ...to.query, register: '1' } }),
  })
  router.beforeEach((to) => {
    if (!isBrowserOnlyPath(to.path)) return true
    void openInBrowser(siteOrigin() + to.fullPath)
    return false
  })
}
