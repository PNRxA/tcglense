// Regenerates `web/public/og-image.png` — the branded 1200x630 social/link-unfurl
// banner used as the site-wide default Open Graph / Twitter image for every page
// that doesn't set its own (card pages override it with the card art). See the
// default wiring in `web/src/lib/seo.ts` + `web/index.html` (issue #77).
//
// The banner is rendered from an inline HTML/SVG template with Playwright's bundled
// Chromium (already a dev dependency for the e2e run) and screenshotted at exactly
// 1200x630, so the committed PNG is reproducible without a design tool — the same
// checked-in-snapshot approach as `api/scripts/gen-sld-drops.mjs`. Re-run after a
// brand/palette/wordmark/tagline change (it is on the "Coupled artifacts" list in
// `docs/design-system.md`):
//
//   cd web && node scripts/gen-og-image.mjs
//
// Requires the web package's dependencies (`npm install` — the brand fonts are read from
// `node_modules/@fontsource-variable/*`) and the Playwright browsers
// (`npx playwright install chromium`).
//
// Look: the "Nightfoil" dark theme from `web/src/assets/main.css` — the violet-cast
// near-black canvas (`--background` oklch(0.157 0.011 285) ≈ #0c0c11, the dark
// theme-color in index.html) with the default PINK accent (dark `--primary`
// oklch(0.719 0.17 356) ≈ #f471a8) for the glow, the mark tile, the "Lense" half of the
// wordmark (the header's `TCG<span class="text-primary">Lense</span>` treatment), the
// chips and the bottom accent bar. The colours are written as the tokens' own oklch()
// values so they match the app exactly. Fonts are the app's: Bricolage Grotesque for the
// wordmark, Inter for the copy, embedded as base64 @font-face so nothing falls back to a
// system face (the script fails if either is not the one that rendered).
//
// The image ships to every deployment, so it names only features every deployment has —
// nothing opt-in (no MCP, no alerts by email), and no domain.

import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'
import { chromium } from 'playwright'

const WIDTH = 1200
const HEIGHT = 630
const HERE = dirname(fileURLToPath(import.meta.url))
const OUT = join(HERE, '..', 'public', 'og-image.png')

// The self-hosted variable fonts the app imports in main.ts, resolved through the web
// package's own node_modules.
const require = createRequire(join(HERE, '..', 'package.json'))
function fontDataUrl(pkg, file) {
  const path = join(dirname(require.resolve(`${pkg}/package.json`)), 'files', file)
  return `data:font/woff2;base64,${readFileSync(path).toString('base64')}`
}
const BRICOLAGE = fontDataUrl(
  '@fontsource-variable/bricolage-grotesque',
  'bricolage-grotesque-latin-wght-normal.woff2',
)
const INTER = fontDataUrl('@fontsource-variable/inter', 'inter-latin-wght-normal.woff2')

// Design tokens (dark theme, default pink accent) — keep in step with main.css.
const BACKGROUND = 'oklch(0.157 0.011 285)' // --background ≈ #0c0c11
const FOREGROUND = 'oklch(0.955 0.007 89)' // --foreground ≈ #f2f0eb
const MUTED_FG = 'oklch(0.80 0.014 80)' // ≈ #c2bdb4, between --muted-foreground and --foreground
const PRIMARY = 'oklch(0.719 0.17 356)' // --primary (dark) ≈ #f471a8
const PRIMARY_DEEP = 'oklch(0.52 0.2 356)' // --primary (light) ≈ #b9186d
const ON_PRIMARY = 'oklch(0.172 0.03 357)' // --primary-foreground (dark) ≈ #1a0a10

// The favicon mark (magnifying glass over a card), the same geometry as
// `web/public/favicon.svg`. The favicon is a near-black tile for light browser chrome; on
// this dark canvas the tile takes the accent (a pink gradient, the way the app's own
// accent fills read), with the card and lens cut out in the dark primary-foreground.
const MARK = `<svg viewBox="0 0 32 32" xmlns="http://www.w3.org/2000/svg">
  <defs><linearGradient id="g" x1="0" y1="0" x2="32" y2="32" gradientUnits="userSpaceOnUse">
    <stop offset="0" stop-color="${PRIMARY}"/><stop offset="1" stop-color="${PRIMARY_DEEP}"/>
  </linearGradient></defs>
  <rect width="32" height="32" rx="7" fill="url(#g)"/>
  <rect x="4.5" y="4.5" width="15" height="18" rx="2.5" fill="${ON_PRIMARY}"/>
  <circle cx="21" cy="21" r="9.2" fill="url(#g)"/>
  <circle cx="21" cy="21" r="6.2" fill="${ON_PRIMARY}"/>
  <circle cx="21" cy="21" r="3" fill="url(#g)"/>
  <line x1="25.4" y1="25.4" x2="28.5" y2="28.5" stroke="${ON_PRIMARY}" stroke-width="3.4" stroke-linecap="round"/>
</svg>`

const FEATURES = ['Prices', 'Collection', 'Decks', 'Sealed', 'Precons']

const html = `<!DOCTYPE html>
<html>
<head><meta charset="utf-8"><style>
  @font-face {
    font-family: 'Bricolage Grotesque Variable'; font-style: normal; font-display: block;
    font-weight: 200 800; src: url(${BRICOLAGE}) format('woff2-variations');
  }
  @font-face {
    font-family: 'Inter Variable'; font-style: normal; font-display: block;
    font-weight: 100 900; src: url(${INTER}) format('woff2-variations');
  }
  * { margin: 0; padding: 0; box-sizing: border-box; }
  html, body { width: ${WIDTH}px; height: ${HEIGHT}px; background: ${BACKGROUND}; }
  .banner {
    width: ${WIDTH}px; height: ${HEIGHT}px;
    display: flex; flex-direction: column; justify-content: center;
    padding: 0 96px 12px; position: relative; overflow: hidden;
    background:
      radial-gradient(760px 520px at 4% -8%, oklch(0.719 0.17 356 / 0.30), transparent 70%),
      radial-gradient(720px 520px at 102% 108%, oklch(0.55 0.16 300 / 0.30), transparent 70%),
      ${BACKGROUND};
    font-family: 'Inter Variable', monospace;
    color: ${FOREGROUND};
  }
  /* Brand accent bar pinned to the bottom edge. */
  .banner::after {
    content: ''; position: absolute; left: 0; right: 0; bottom: 0; height: 12px;
    background: linear-gradient(90deg, ${PRIMARY_DEEP}, ${PRIMARY} 55%, oklch(0.72 0.13 320));
  }
  .lockup { display: flex; align-items: center; gap: 36px; }
  .mark {
    width: 136px; height: 136px; flex: none;
    filter: drop-shadow(0 14px 36px oklch(0.719 0.17 356 / 0.38));
  }
  .mark svg { width: 100%; height: 100%; display: block; }
  .wordmark {
    font-family: 'Bricolage Grotesque Variable', monospace;
    font-size: 128px; font-weight: 700; letter-spacing: -0.035em; line-height: 1;
  }
  .wordmark span { color: ${PRIMARY}; }
  .headline {
    margin-top: 46px; font-family: 'Bricolage Grotesque Variable', monospace;
    font-size: 58px; font-weight: 700; letter-spacing: -0.025em; line-height: 1.05;
  }
  .tagline {
    margin-top: 16px; max-width: 1000px; font-size: 34px; font-weight: 450;
    line-height: 1.3; color: ${MUTED_FG}; letter-spacing: -0.012em; text-wrap: balance;
  }
  .features { margin-top: 40px; display: flex; flex-wrap: nowrap; gap: 14px; }
  .chip {
    font-size: 27px; font-weight: 600; letter-spacing: -0.005em; color: ${PRIMARY};
    padding: 9px 24px; border-radius: 999px; white-space: nowrap;
    background: oklch(0.719 0.17 356 / 0.13); border: 2px solid oklch(0.719 0.17 356 / 0.34);
  }
</style></head>
<body>
  <div class="banner">
    <div class="lockup">
      <div class="mark">${MARK}</div>
      <div class="wordmark">TCG<span>Lense</span></div>
    </div>
    <div class="headline">Your collection, priced every day.</div>
    <div class="tagline">
      Daily singles and sealed prices, your wish list, and your decks.
    </div>
    <div class="features">
      ${FEATURES.map((f) => `<span class="chip">${f}</span>`).join('')}
    </div>
  </div>
</body>
</html>`

const browser = await chromium.launch()
try {
  const page = await browser.newPage({
    viewport: { width: WIDTH, height: HEIGHT },
    deviceScaleFactor: 1,
  })
  await page.setContent(html, { waitUntil: 'networkidle' })
  // Wait for both faces, then prove they are what rendered — a silent fallback to a system
  // font would ship an off-brand card.
  const loaded = await page.evaluate(async () => {
    await document.fonts.ready
    return [...document.fonts].filter((f) => f.status === 'loaded').map((f) => f.family)
  })
  for (const family of ['Bricolage Grotesque Variable', 'Inter Variable']) {
    if (!loaded.some((name) => name.replace(/['"]/g, '') === family)) {
      throw new Error(`font did not load: ${family} (loaded: ${loaded.join(', ') || 'none'})`)
    }
  }
  // …and that each block actually set in its face: the same text in the fallback family
  // measures differently when the brand font is the one on screen. The fallback is
  // monospace on purpose — a stack ending in a system sans could be Inter itself on some
  // machines and hide a failed load.
  const fallbacks = await page.evaluate(() =>
    ['.wordmark', '.headline', '.tagline'].filter((selector) => {
      const el = document.querySelector(selector)
      const probe = el.cloneNode(true)
      probe.style.fontFamily = getComputedStyle(el).fontFamily.split(',').pop()
      probe.style.position = 'absolute'
      probe.style.visibility = 'hidden'
      probe.style.width = 'max-content'
      probe.style.maxWidth = 'none'
      el.parentElement.appendChild(probe)
      const real = el.cloneNode(true)
      real.style.position = 'absolute'
      real.style.visibility = 'hidden'
      real.style.width = 'max-content'
      real.style.maxWidth = 'none'
      el.parentElement.appendChild(real)
      const same = probe.getBoundingClientRect().width === real.getBoundingClientRect().width
      probe.remove()
      real.remove()
      return same
    }),
  )
  if (fallbacks.length) throw new Error(`fell back to a system font: ${fallbacks.join(', ')}`)
  // Nothing may spill past the canvas or wrap the chip row (unfurlers crop the edges).
  const overflow = await page.evaluate(() => {
    const features = document.querySelector('.features')
    const banner = document.querySelector('.banner')
    return features.scrollWidth > features.clientWidth || banner.scrollHeight > banner.clientHeight
  })
  if (overflow) throw new Error('the banner content overflows its 1200x630 frame')
  await page.screenshot({ path: OUT, clip: { x: 0, y: 0, width: WIDTH, height: HEIGHT } })
  console.log(`Wrote ${OUT} (${WIDTH}x${HEIGHT})`)
} finally {
  await browser.close()
}
