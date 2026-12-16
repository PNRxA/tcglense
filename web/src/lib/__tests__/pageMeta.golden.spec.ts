// @vitest-environment-options {"url": "https://example.test/"}
//
// The golden fixture shared with the API (`api/src/handlers/spa/golden_tests.rs` reads the
// very same file): each case is a page function's input — the wire DTOs a view holds — and
// the head metadata it must produce. The API renders these tags into the HTML it serves for
// the same URLs, so the two sides must agree exactly; this spec pins the client half, the
// cargo test the Rust half. Absolute URLs are built against `https://example.test` (this
// file's jsdom origin, the fixture's `origin`, the Rust test's `PUBLIC_SITE_URL`).
//
// Changing a page's wording on purpose: rerun with `UPDATE_PAGE_META_GOLDEN=1` to rewrite the
// expectations from this module, review the fixture diff, then port the change to the Rust
// side until `cargo test spa::` passes again.

import { readFileSync, writeFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import {
  KEYWORD_HUB_META,
  RELEASES_HUB_META,
  RULES_HUB_META,
  cardPageMeta,
  commanderStatsPageMeta,
  homePageMeta,
  keywordIndexPageMeta,
  keywordPageMeta,
  preconPageMeta,
  preconStatsPageMeta,
  releasesPageMeta,
  rulePageMeta,
  rulesPageMeta,
  sealedBrowsePageMeta,
  sealedProductPageMeta,
  setPageMeta,
  type PageMeta,
} from '@/lib/pageMeta'
import { SITE_NAME } from '@/lib/seo'

// Relative to the vitest root (`web/`): under jsdom `import.meta.url` is not a file URL.
const FIXTURE = resolve(process.cwd(), 'src/lib/__tests__/fixtures/page-meta-golden.json')

interface GoldenCase {
  name: string
  page: string
  // The fixture is wire JSON; each page function reads the fields its view reads.
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  args: Record<string, any>
  expected?: Record<string, unknown>
}

interface Golden {
  origin: string
  cases: GoldenCase[]
}

const golden = JSON.parse(readFileSync(FIXTURE, 'utf8')) as Golden

function build(c: GoldenCase): PageMeta {
  const a = c.args
  switch (c.page) {
    case 'home':
      return homePageMeta()
    case 'card':
      return cardPageMeta(a.game, a.card ?? undefined, a.notFound)
    case 'set':
      return setPageMeta(a.game, a.code, a.set ?? undefined, a.notFound)
    case 'sealedProduct':
      return sealedProductPageMeta(a.game, a.product ?? undefined, a.components, a.notFound)
    case 'sealedBrowse':
      return sealedBrowsePageMeta(a.game, a.gameName, a.code ?? undefined, a.setName, a.notFound)
    case 'precon':
      return preconPageMeta(a.game, a.gameName, a.precon ?? undefined, a.notFound)
    case 'keyword':
      return keywordPageMeta(a.game, a.gameName, a.entry ?? undefined, a.notFound)
    case 'keywordIndex':
      return keywordIndexPageMeta(a.game, a.gameName, a.notFound)
    case 'keywordHub':
      return KEYWORD_HUB_META
    case 'rules':
      return rulesPageMeta(a.game, a.gameName, a.search, a.missing)
    case 'rule':
      return rulePageMeta(a.game, a.lookup ?? undefined, a.notFound)
    case 'rulesHub':
      return RULES_HUB_META
    case 'releases':
      return releasesPageMeta(a.game, a.gameName, a.notFound)
    case 'releasesHub':
      return RELEASES_HUB_META
    case 'preconStats':
      return preconStatsPageMeta(a.game, a.gameName, a.notFound)
    case 'commanderStats':
      return commanderStatsPageMeta(a.game, a.gameName, a.notFound)
    default:
      throw new Error(`unknown golden page kind: ${c.page}`)
  }
}

/** The head as `usePageMeta` renders it: the page meta plus the document title it derives. The
 * JSON round trip drops `undefined` fields, so an absent tag is an absent key on both sides. */
function rendered(meta: PageMeta): Record<string, unknown> {
  return JSON.parse(
    JSON.stringify({
      ...meta,
      documentTitle: meta.title ? `${meta.title} · ${SITE_NAME}` : SITE_NAME,
    }),
  )
}

if (process.env.UPDATE_PAGE_META_GOLDEN) {
  for (const c of golden.cases) c.expected = rendered(build(c))
  writeFileSync(FIXTURE, `${JSON.stringify(golden, null, 2)}\n`)
}

describe('page meta golden fixture (shared with the API)', () => {
  it('runs on the fixture origin', () => {
    expect(window.location.origin).toBe(golden.origin)
    expect(golden.cases.length).toBeGreaterThan(20)
  })

  it.each(golden.cases)('$name', (c) => {
    expect(c.expected, 'fixture case has no expectation').toBeDefined()
    expect(rendered(build(c))).toEqual(c.expected)
  })
})
