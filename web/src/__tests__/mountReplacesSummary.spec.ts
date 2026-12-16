import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'
import { createApp, defineComponent, h } from 'vue'

// The server puts a plain-text summary of the page inside `#app` for crawlers and no-JS
// readers. `main.ts` does a plain client `createApp(App).mount('#app')` (no `createSSRApp`,
// no hydration), which must replace that markup wholesale rather than hydrate or append to it.
describe('mounting over a server-emitted #app summary', () => {
  afterEach(() => {
    document.body.innerHTML = ''
  })

  it('replaces every pre-existing child of #app with the app', () => {
    document.body.innerHTML = `
      <div id="app">
        <main><h1>Sol Ring</h1><p>Artifact · Commander Masters</p>
        <a href="/cards/mtg/sets/cmm">Commander Masters</a></main>
      </div>`
    const App = defineComponent({ render: () => h('div', { class: 'app-root' }, 'live app') })

    const app = createApp(App)
    app.mount('#app')

    const root = document.getElementById('app')!
    expect(root.children).toHaveLength(1)
    expect(root.firstElementChild!.className).toBe('app-root')
    expect(root.textContent).toBe('live app')
    expect(root.querySelector('h1')).toBeNull()
    expect(root.querySelector('a')).toBeNull()

    // Unmounting leaves an empty container — nothing of the summary comes back.
    app.unmount()
    expect(root.textContent).toBe('')
  })

  it('is how main.ts mounts: a plain client app, never SSR hydration', () => {
    // Relative to the vitest root (`web/`): under jsdom `import.meta.url` is not a file URL.
    const main = readFileSync(resolve(process.cwd(), 'src/main.ts'), 'utf8')
    expect(main).toContain('createApp(')
    expect(main).toMatch(/\.mount\(\s*['"]#app['"]\s*\)/)
    expect(main).not.toMatch(/createSSRApp|hydrate/)
  })
})
