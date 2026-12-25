// The per-page `<head>` wording of every catalog page the API also renders server-side:
// each covered view's title, description, canonical path, preview image, `og:type`, robots
// flag and JSON-LD, as one pure function per page.
//
// The API serves these URLs' HTML with the same tags already in it (`api/src/handlers/spa/`),
// so a crawler that never runs JavaScript sees the page's real title, and the browser tab
// doesn't flash the site default. That only works if the two agree exactly: the Rust side is a
// port of this module (`handlers/spa/pages.rs` + `structured.rs`), and both are pinned to the
// same golden fixture (`lib/__tests__/fixtures/page-meta-golden.json`) — a wording change here
// fails `pageMeta.golden.spec.ts` until the fixture is updated, and then `cargo test` until the
// Rust port is. Change the two in step.
//
// Views call these through `usePageMeta(pageMetaOptions(() => …))`; nothing here touches Vue
// or the DOM (absolute URLs go through `absoluteUrl`, which reads the site origin).

import type {
  Card,
  KeywordEntry,
  KeywordKind,
  PreconDeckDetail,
  Product,
  ProductComponent,
  RuleLookup,
} from '@/lib/api'
import { ApiError, cardImageUrl, productImageUrl } from '@/lib/api'
import { KIND_LABELS, glossaryPath, keywordPath } from '@/lib/keywords'
import { preconStatsPath } from '@/lib/precons'
import { productTypeLabel } from '@/lib/productType'
import { commanderStatsPath } from '@/lib/commanderStats'
import { releasesPath } from '@/lib/releases'
import { ruleCrumbs, ruleLabel, ruleMetaDescription, rulePath, rulesPath } from '@/lib/rules'
import { type PageMetaOptions } from '@/lib/seo'
import { absoluteUrl } from '@/lib/siteUrl'
import {
  breadcrumbList,
  cardCrumbs,
  cardMetaDescription,
  cardProductNode,
  definedTermNode,
  definedTermSetNode,
  graph,
  keywordCrumbs,
  keywordMetaDescription,
  preconCrumbs,
  productMetaDescription,
  sealedCrumbs,
  sealedProductNode,
} from '@/lib/structuredData'

/** One page's head metadata, resolved: what `usePageMeta` renders and the API mirrors.
 * `title` is without the site suffix; an absent field means "the site default". */
export interface PageMeta {
  title?: string
  description?: string
  canonicalPath?: string
  image?: string
  type?: string
  noindex: boolean
  jsonLd?: Record<string, unknown>
}

/** Feed a reactive [`PageMeta`] into `usePageMeta`, one getter per tag. */
export function pageMetaOptions(meta: () => PageMeta): PageMetaOptions {
  return {
    title: () => meta().title,
    description: () => meta().description,
    canonicalPath: () => meta().canonicalPath,
    image: () => meta().image,
    type: () => meta().type,
    noindex: () => meta().noindex,
    jsonLd: () => meta().jsonLd,
  }
}

/** Whether a fetch failed with the API's 404 — the entity the URL names doesn't exist, so the
 * page is a soft 404 (`noindex`), matching the real 404 the API serves for the same URL. Any
 * other failure (a 5xx, offline) is transient and says nothing about the URL. */
export function isNotFound(error: unknown): boolean {
  return error instanceof ApiError && error.status === 404
}

// ---------- Home ----------

export const HOME_DESCRIPTION =
  'Browse every set, card, sealed product, and preconstructed deck, chart daily prices, ' +
  'build and analyse decks, and track your collection and wish list.'

export function homePageMeta(): PageMeta {
  return { description: HOME_DESCRIPTION, canonicalPath: '/', noindex: false }
}

// ---------- Cards ----------

/** A card's page. `notFound` is the card fetch's 404 (an unknown id is a soft 404 — never an
 * indexable page). The image is `normal` because it is the one size that stays a JPEG (`large`
 * is a WebP, which some link-preview scrapers don't render). */
export function cardPageMeta(game: string, card: Card | undefined, notFound = false): PageMeta {
  if (!card) return { type: 'product', noindex: notFound }
  const image = card.has_image ? absoluteUrl(cardImageUrl(game, card.id, 'normal')) : undefined
  return {
    // The set name disambiguates reprints (same card across sets) in the tab title + SERP.
    title: `${card.name} · ${card.set_name}`,
    description: cardMetaDescription(card),
    canonicalPath: `/cards/${game}/cards/${card.id}`,
    image,
    type: 'product',
    noindex: false,
    // A schema.org `Product` node (name, stats, oracle text, and the tracked price as `offers`)
    // plus a `BreadcrumbList`, in one `@graph`. An unpriced card yields no Product node.
    jsonLd: graph(cardProductNode(game, card, image), breadcrumbList(cardCrumbs(game, card))),
  }
}

/** A card set's page. The canonical is the URL's own code (as typed), the title the set's
 * name once loaded, else the code. An unknown code (`notFound`) is `noindex` with no canonical
 * — the soft-404 signal. */
export function setPageMeta(
  game: string,
  code: string,
  set: { name: string } | undefined,
  notFound = false,
): PageMeta {
  return {
    title: set?.name ?? code.toUpperCase(),
    description: set
      ? `Browse cards from ${set.name} on TCGLense, with singles prices tracked over time.`
      : undefined,
    canonicalPath: notFound ? undefined : `/cards/${game}/sets/${code}`,
    noindex: notFound,
  }
}

// ---------- Sealed ----------

/** A sealed product's page. `components` is its composition ("what's in the box"), folded into
 * the description + JSON-LD once it loads. */
export function sealedProductPageMeta(
  game: string,
  product: Product | undefined,
  components: ProductComponent[],
  notFound = false,
): PageMeta {
  if (!product) return { type: 'product', noindex: notFound }
  const typeLabel = productTypeLabel(product.product_type)
  const setName = product.set_name ?? product.set_code.toUpperCase()
  const image = product.has_image
    ? absoluteUrl(productImageUrl(game, product.id, 'normal'))
    : undefined
  return {
    title: product.name,
    description: productMetaDescription(product, typeLabel, setName, components),
    canonicalPath: `/sealed/${game}/${product.id}`,
    image,
    type: 'product',
    noindex: false,
    jsonLd: graph(
      sealedProductNode(game, product, typeLabel, setName, components, image),
      breadcrumbList(sealedCrumbs(game, product)),
    ),
  }
}

/** The sealed browse: every product of a game, or (`code` given — lowercase, as stored) one
 * set's. `setName` is the scoped set's resolved display name (the facet list's, else the
 * upper-cased code). A scoped code no product carries (`notFound`) is `noindex` with no
 * canonical. */
export function sealedBrowsePageMeta(
  game: string,
  gameName: string,
  code: string | undefined,
  setName: string,
  notFound = false,
): PageMeta {
  if (!code) {
    return {
      title: `${gameName} sealed products`,
      description:
        `Browse and filter sealed ${gameName} products — booster boxes, bundles and ` +
        `decks — with current prices and price history on TCGLense.`,
      canonicalPath: `/sealed/${game}/products`,
      noindex: false,
    }
  }
  return {
    title: `${setName} sealed products — ${gameName}`,
    description:
      `Browse sealed ${gameName} products from ${setName} — booster boxes, ` +
      `bundles and decks — with current prices and price history on TCGLense.`,
    canonicalPath: notFound ? undefined : `/sealed/${game}/sets/${code}`,
    noindex: notFound,
  }
}

// ---------- Precons ----------

/** A preconstructed deck's page. The set disambiguates the title: 278 of 2,274 precon titles
 * collide without it. A slug that resolves to nothing is `noindex` with no canonical — the
 * soft-404 signal. */
export function preconPageMeta(
  game: string,
  gameName: string,
  precon: PreconDeckDetail | undefined,
  notFound = false,
): PageMeta {
  if (!precon) return { title: 'Preconstructed deck', noindex: notFound }
  const setLabel = precon.set_name ?? precon.set_code.toUpperCase()
  return {
    title: `${precon.name} — ${precon.deck_type} · ${setLabel}`,
    description:
      `The full decklist for ${precon.name}, the ${precon.deck_type} from ` +
      `${setLabel} — ${precon.card_count} cards, with prices, on TCGLense.`,
    canonicalPath: `/decks/${game}/precons/${precon.slug}`,
    noindex: notFound,
    // Breadcrumbs, plus a Product node when the deck ships in a sealed product the catalog
    // prices. The price is the product's own: `summary.total_value_usd` is a sum of singles
    // and would be a fabricated offer (see structuredData.ts's header).
    jsonLd: graph(
      breadcrumbList(preconCrumbs(game, gameName, precon.name)),
      precon.product
        ? sealedProductNode(
            game,
            precon.product,
            productTypeLabel(precon.product.product_type),
            setLabel,
            [],
          )
        : null,
    ),
  }
}

// ---------- Keyword glossary ----------

export const KEYWORD_HUB_META: PageMeta = {
  title: 'Trading card game keyword glossaries',
  description:
    'Look up what any trading-card keyword does — every keyword ability, keyword action ' +
    'and ability word explained, with the cards that use it.',
  canonicalPath: '/keywords',
  noindex: false,
}

/** A game's glossary index. `notFound` = the game isn't in the loaded games registry (the API
 * answers that URL a real 404): `noindex`, with no canonical or JSON-LD. */
export function keywordIndexPageMeta(game: string, gameName: string, notFound = false): PageMeta {
  if (notFound) return { title: `${gameName} keyword glossary`, noindex: true }
  return {
    title: `${gameName} keyword glossary`,
    description:
      `Every ${gameName} keyword ability, keyword action and ability word explained — ` +
      'look up what each one does and see the cards that use it.',
    // Fixed: the filter and kind tabs are local state and never touch the URL.
    canonicalPath: glossaryPath(game),
    noindex: false,
    jsonLd: graph(definedTermSetNode(game, gameName)),
  }
}

/** A keyword's page. The definition leads the description (it is the answer a search wants);
 * an unknown slug is `noindex` with no canonical. */
export function keywordPageMeta(
  game: string,
  gameName: string,
  entry: KeywordEntry | undefined,
  notFound = false,
): PageMeta {
  if (!entry) return { noindex: notFound }
  const kind: KeywordKind = entry.kind
  return {
    title: `${entry.name} — ${gameName} ${KIND_LABELS[kind].toLowerCase()}`,
    description: keywordMetaDescription(entry),
    canonicalPath: keywordPath(game, entry.slug),
    noindex: notFound,
    jsonLd: graph(
      definedTermNode(game, gameName, entry),
      breadcrumbList(keywordCrumbs(game, entry.name)),
    ),
  }
}

// ---------- Comprehensive Rules ----------

export const RULES_HUB_META: PageMeta = {
  title: 'Trading card game Comprehensive Rules',
  description:
    'Browse and search the Comprehensive Rules of trading card games — every section, rule ' +
    'and subrule, with the glossary, linked by number.',
  canonicalPath: '/rules',
  noindex: false,
}

/** A game's rules contents (`search` = the committed `?q=`, blank for none). A search is a
 * view of this page, so every `?q=` shares its canonical; a game with no rules is `noindex`. */
export function rulesPageMeta(
  game: string,
  gameName: string,
  search: string,
  missing = false,
): PageMeta {
  return {
    title: search
      ? `“${search}” — ${gameName} Comprehensive Rules`
      : `${gameName} Comprehensive Rules`,
    description:
      `Browse and search the ${gameName} Comprehensive Rules — every section, rule and ` +
      'subrule plus the glossary, linked by number. Unofficial; the official document governs.',
    canonicalPath: missing ? undefined : rulesPath(game),
    noindex: missing,
  }
}

/** One rule's page (any section, rule or subrule). An unknown number is `noindex`. */
export function rulePageMeta(
  game: string,
  lookup: RuleLookup | undefined,
  notFound = false,
): PageMeta {
  if (!lookup) return { noindex: notFound }
  const rule = lookup.rule
  return {
    title: `${ruleLabel(rule)} — Comprehensive Rules`,
    description: ruleMetaDescription(rule, lookup.source, lookup.children[0]),
    canonicalPath: rulePath(game, rule.number),
    noindex: notFound,
    jsonLd: graph(breadcrumbList(ruleCrumbs(game, lookup.ancestors, rule))),
  }
}

// ---------- Release calendar ----------

export const RELEASES_HUB_META: PageMeta = {
  title: 'Release calendar',
  description:
    'Upcoming and recent trading-card game releases by month — sets, Secret Lair drops, ' +
    'preconstructed decks and sealed products — with release dates and a day-before heads-up.',
  canonicalPath: '/releases',
  noindex: false,
}

/** A game's release calendar. `notFound` = the game isn't in the loaded games registry (the
 * API answers that URL a real 404): `noindex`, with no canonical. */
export function releasesPageMeta(game: string, gameName: string, notFound = false): PageMeta {
  if (notFound) return { title: `${gameName} release calendar`, noindex: true }
  return {
    title: `${gameName} release calendar`,
    description:
      `Upcoming and recent ${gameName} releases by month — sets, Secret Lair drops, ` +
      `preconstructed decks and sealed products, with release dates from the catalog and a ` +
      `day-before heads-up on TCGLense.`,
    canonicalPath: releasesPath(game),
    noindex: false,
  }
}

// ---------- Precon catalog stats ----------

/** A game's preconstructed-deck catalog stats — the stats hub's `precons` page, titled like its
 * siblings (`useStatsSubpage`: `<page> · <game> statistics`). `notFound` = the game isn't in the
 * loaded games registry (the API answers that URL a real 404): `noindex`, with no canonical. */
export function preconStatsPageMeta(game: string, gameName: string, notFound = false): PageMeta {
  const title = `Preconstructed decks · ${gameName} statistics`
  if (notFound) return { title, noindex: true }
  return {
    title,
    description:
      `Stats across every ${gameName} preconstructed deck — the cards printed in the most ` +
      `precons, decks released per year by type, colour-identity coverage, and estimated ` +
      `value against MSRP, on TCGLense.`,
    canonicalPath: preconStatsPath(game),
    noindex: false,
  }
}

// ---------- Commander landscape ----------

/** A game's commander landscape — the stats hub's `commander` page, titled like its siblings
 * (`useStatsSubpage`: `<page> · <game> statistics`). `notFound` = the game isn't in the loaded
 * games registry (the API answers that URL a real 404): `noindex`, with no canonical. */
export function commanderStatsPageMeta(game: string, gameName: string, notFound = false): PageMeta {
  const title = `Commander landscape · ${gameName} statistics`
  if (notFound) return { title, noindex: true }
  return {
    title,
    description:
      `How many ${gameName} cards can lead a Commander deck in each of the 32 colour ` +
      `identities and how that has grown by year — with the most popular commanders, the ` +
      `combo database by colour and bracket, and the Game Changers list.`,
    canonicalPath: commanderStatsPath(game),
    noindex: false,
  }
}
