// Self-hosted Inter (variable weight), the brand sans font applied via --font-sans in
// main.css. Bundled into the build's render-blocking stylesheet, so there's no
// third-party request on the critical path (the old Google Fonts @import was a
// render-blocking hop that, moreover, was never actually applied).
import '@fontsource-variable/inter/index.css'
// Bricolage Grotesque (variable weight), the display face applied to headings via
// --font-heading in main.css (see docs/design-system.md).
import '@fontsource-variable/bricolage-grotesque/index.css'
import './assets/main.css'
// MTG mana/cost symbol icon font (used by ManaSymbols.vue to render `{W}`, `{T}`, …).
// The woff2 override must load AFTER the package CSS to win the "Mana" @font-face.
import 'mana-font/css/mana.css'
import './assets/mana-font.css'

import { createApp, type Component } from 'vue'
import { createPinia } from 'pinia'
import { VueQueryPlugin } from '@tanstack/vue-query'

import App from './App.vue'
import router from './router'
import { isNativeApp } from './lib/platform'
import { createQueryClient } from './lib/queryClient'
import { loadBoot } from './native/load'

function start(root: Component) {
  const app = createApp(root)

  app.use(createPinia())
  app.use(router)
  // vue-query owns server state (prices, collection, set-completion); Pinia keeps
  // owning auth/session and other client state.
  app.use(VueQueryPlugin, { queryClient: createQueryClient() })

  app.mount('#app')
}

// The packaged app changes a few routes before the router starts (docs/mobile-app.md).
if (isNativeApp()) void loadBoot().then((native) => start(native.bootNativeApp(router)))
else start(App)
