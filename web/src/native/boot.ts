import type { Component } from 'vue'
import type { Router } from 'vue-router'
import { API_URL } from '@/lib/api/client'
import { setFallbackSiteOrigin } from '@/lib/siteUrl'
import AppRoot from './AppRoot.vue'
import { installAppRoutes } from './routes'

/** Prepare the packaged app before the router's first navigation; answers its root component. */
export function bootNativeApp(router: Router): Component {
  // The page's own origin (`capacitor://localhost`) is no address to share or sign in at.
  setFallbackSiteOrigin(import.meta.env.VITE_PUBLIC_SITE_URL || new URL(API_URL).origin)
  installAppRoutes(router)
  return AppRoot
}
