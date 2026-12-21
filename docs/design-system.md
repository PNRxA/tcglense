# Design system — "Nightfoil" + a switchable accent

The app's visual identity, defined entirely as design tokens in
[`web/src/assets/main.css`](../web/src/assets/main.css) and consumed through ordinary
Tailwind utilities (`bg-primary`, `text-success`, `shadow-lift`, …). This document is the
rationale and the rulebook; the CSS file is the single source of values. Change them
together.

## Identity

- **Light mode is warm paper**: card-stock whites (`--background` ≈ oklch 0.983 hue 85),
  ink-brown foreground, warm gray borders. **Dark mode is "nightfoil"**: a violet-cast
  near-black canvas (hue ≈ 285) with the same warm foreground, so card artwork reads like
  foils on a dark table.
- **The brand hue is a user-switchable accent, pink by default** (`--primary`/`--ring`):
  links, solid buttons, focus rings, hover borders (`hover:border-ring/60`), the
  wordmarks in header and footer, icon wells, and the home page's tinted panels all pick
  it up through the tokens. Light mode runs each hue dark enough for AA text-on-white;
  dark mode brightens it and flips the foreground pair. See "Accent presets" below for
  how the choice flows.
- **Type**: Inter Variable for UI/body (`--font-sans`), **Bricolage Grotesque Variable**
  for headings (`--font-heading`, applied to `h1–h4` in the base layer and to the
  wordmark via the `font-heading` utility). Both are self-hosted `@fontsource` packages
  imported in `web/src/main.ts` — nothing on the critical path fetches third-party.
- Radius stays `--radius: 0.625rem`; the identity comes from color and type, not novelty
  corners.

## Token vocabulary

Beyond the stock shadcn set, the system defines (light and dark values each, all consumed
as Tailwind colors):

| Token | Meaning | Not for |
|---|---|---|
| `success` (+`-foreground`) | good / up / legal / won / connected | decorating things that aren't state |
| `warning` (+`-foreground`) | caution / restricted / triggered / unfinished | foil printings (see `foil`) |
| `info` (+`-foreground`) | neutral notice | a fourth chart series |
| `destructive` | bad / banned / down / dead (stock token, now the only red) | — |
| `foil` | the gold shimmer marking a *foil printing* (scan surfaces) | warnings — same hue family, different meaning |
| `rarity-uncommon/rare/mythic` | rarity chips (silver / gold / ember); common stays `bg-muted` | — |
| `mana-white/blue/black/red/green/multicolor/colorless` (+ `mana-white-edge`, `mana-black-edge`) | colour-identity swatches: the holdings breakdown, the set stats panel, the deck composition bars, the almanac's colour series | state of any kind; the accent |
| `shadow-card` / `shadow-lift` | resting / hover elevation, theme-swapped (light casts warm ink; dark needs true black at high opacity to read) | ad-hoc `dark:shadow-[…]` literals |

**The chip idiom** (how every status/domain tint is built): `bg-<token>/15` fill,
`border-<token>/40` border, `text-<token>` text — the token itself is the *text-strength*
color per theme, so no `dark:` companion is ever needed. Solid badges use
`bg-<token> text-<token>-foreground`.

**Never hard-code a palette class (`emerald`/`amber`/`red`/…) for state.** The 2026-08
migration folded ~150 of those onto the tokens above. Deliberately still literal:
camera-overlay chrome
(`ScanCameraSurface` — composited over live video, theme-independent), the footer's rose
heart, and `KeywordKindChip`'s taxonomy hues (a candidate for `info`-family tokens later).

**A binder's cover colour is data, not design** — the one colour applied through an inline
`style` rather than a class: the owner picks any `#rrggbb`, so `BinderCover` (its front-cover
display window included), `BinderSpread`'s frame, the open binder's front cover
(`BinderCoverPage`), the form's cover miniature (`BinderCoverField`) and the colour dots paint it via `lib/binderColor.ts` (`binderCoverStyle` /
`normalizeBinderColor`). Anything drawn **on** a cover takes the ink `binderInk` derives from
it (white or near-black, whichever has the higher WCAG contrast — every preset clears 3:1,
pinned by `binderColor.spec.ts`) and tints by `color-mix(… currentColor …)`, never a token or
palette class, so it reads on any cover in either theme. Everything around the cover (slots,
chips off the cover, the "Not in collection" `warning` badge, the `foil` sheen) stays tokens.

## Mana swatches

The seven colour-identity buckets paint from the `--mana-*` tokens, one light/dark pair
each, through one seam: `lib/holdingBreakdown.ts` (`bucketColor` for the fill, `bucketEdge`
for the hairline, `swatchStyle` to paint both, `deckStatSwatch` for the deck composition).
`lib/setStats.ts` and `lib/almanac.ts` take their swatches from it, so a value change in
`main.css` moves every surface at once. The deck composition's API still ships a literal
hex per colour (`handlers/decks/analysis/stats.rs` `COLORS` — a theme-less hint for API
and terminal clients); the SPA ignores it for the six colour keys (`W U B R G C`, mapped in
`MANA_CODES` — keep it in step with that `COLORS` table) and paints the token instead.

**Rule: ≥ 3:1 against the surface the mark sits on, in both themes** — for a bar that is
its `bg-muted` track (the stricter of track and `card`). Where a fill can meet it while still
reading as its colour, shift the fill. The two **poles** can't: a light-mode white that
clears 3:1 on `muted` is a mid-grey (L ≈ 0.6, indistinguishable from colourless), and so is
a dark-mode black. So white-in-light and black-in-dark keep an identity fill and draw a
1px **inset** hairline (`--mana-white-edge` / `--mana-black-edge`, `box-shadow: inset 0 0 0
1px …` — inset so the bar's length and rounding are the fill's) that clears 3:1 instead;
each edge token is `transparent` in the theme whose fill already passes. Never fix a pole by
greying its fill.

Receipts (2026-12, WCAG contrast vs `card` / `muted`):

| Token | Light | Dark |
|---|---|---|
| `mana-white` | oklch(0.94 0.035 95) — 1.17 / 1.05, **edge** oklch(0.58 0.03 80) 4.22 / 3.78 | oklch(0.93 0.035 95) — 14.7 / 12.7 |
| `mana-blue` | oklch(0.623 0.188 259.8) — 3.62 / 3.24 | same — 4.89 / 4.23 |
| `mana-black` | oklch(0.373 0.034 259.7) — 10.1 / 9.07 | oklch(0.4 0.03 265) — 1.95 / 1.69, **edge** oklch(0.64 0.02 270) 5.34 / 4.62 |
| `mana-red` | oklch(0.637 0.208 25.3) — 3.70 / 3.31 | same — 4.78 / 4.14 |
| `mana-green` | oklch(0.6 0.16 148) — 3.63 / 3.24 | oklch(0.723 0.192 149.6) — 7.90 / 6.84 |
| `mana-multicolor` | oklch(0.635 0.13 85) — 3.41 / 3.05 | oklch(0.795 0.162 86) — 9.37 / 8.11 |
| `mana-colorless` | oklch(0.6 0.012 286) — 3.89 / 3.48 | oklch(0.712 0.014 286) — 7.02 / 6.08 |

(Before the tokens these were one theme-less hex set — `#e5e7eb` white was 1.09:1 on the
light track and `#374151` black 1.51:1 on the dark one; light green, gold and colourless
also missed 3:1.) The mana set is domain-fixed hues, not a categorical chart palette, so it
is not run through the CVD validator — every bar carries its colour's name as a text label.
The almanac's own swatches (`HeatGrid`, `AlmanacChartCard`, `YearChart`) still outline the
white and black series with their `outlined` flag (`ring-muted-foreground/60`, both
themes) on top of the token fills.

## Accent presets

The brand hue is a **server-side account setting** limited to a validated preset list —
free-form colors are deliberately rejected, because every preset ships with the AA
receipts below and an arbitrary hex could not.

- **Vocabulary**: `pink` (default) · `ember` · `violet` · `teal` · `blue` · `green`,
  defined twice and pinned by tests on both sides, like the life-counter layout slugs:
  `api/src/accent.rs` (`SUPPORTED_ACCENTS`, what `PUT /api/auth/accent` accepts, 422
  otherwise) and `web/src/lib/accent.ts` (`ACCENT_OPTIONS`, what the settings picker
  offers and the store validates). A slug added on one side only is either rejected by
  the API or renders as the default.
- **Storage**: `users.accent` (migration 70, default `pink`), riding the `User` DTO like
  `currency`; the update handler takes `WritableUser` (read-only API key = 403) and the
  route is in the OpenAPI `INTENTIONALLY_UNDOCUMENTED` allow-list with the other
  account-preference flows.
- **Application**: `stores/accent.ts` resolves account-accent-wins-over-local and stamps
  `data-accent` on `<html>`; `main.css`'s `[data-accent='<slug>']` blocks override only
  the brand trio (`--primary`, `--primary-foreground` in dark, `--ring`; the sidebar
  mirrors reference `var(--primary)` so they follow for free). The resolved accent is
  mirrored into `localStorage['tcglense_accent']`, which the `index.html` no-FOUC script
  stamps pre-mount — signed-in users get their accent on first paint, before auth
  restores. The picker lives on the authed settings page only; a device that has never
  seen a signed-in accent shows the default, and the mirror deliberately survives
  logout (like the theme choice), so the device keeps its last-seen look. The inline
  no-FOUC slug list is a third copy of the vocabulary, pinned by `accent.spec.ts`.
- **CSS ordering is load-bearing**: a preset's light block (`:root[data-accent=…]`,
  specificity 0-2-0) outranks the bare `.dark` block (0-1-0), so every preset's
  `.dark[data-accent=…]` twin must come after it — never add a light block without its
  twin (the comment above the blocks says the same).
- **Adding a preset** means: both slug lists (+ their pinning tests), a light/dark pair in
  `main.css` proven AA in *three roles* — fill under its `--primary-foreground`, link
  text on `--background`, **and text on its own tinted chip** (`bg-primary/15
  text-primary`, the strictest: light hues need L ≈ 0.48–0.52) — a swatch hex in
  `ACCENT_OPTIONS`, and the receipts noted here.
- **What the accent must never touch**: status tokens, rarity/foil, and the chart palette
  — charts are CVD-validated as a fixed set (below), which a per-user hue swap would
  silently invalidate.

## Shell and layout

- **Shell** (`App.vue`): a top bar that is **not** sticky, then the sidebar (`sticky top-0`,
  232px at `lg`, a 64px icon rail between `md` and `lg`) beside the page; below `md` a fixed
  bottom tab bar instead. The rail's first button opens the 232px form **over** the page, so the
  page column keeps its width. Because the top bar scrolls away, a view's own `sticky top-*` is
  measured from the viewport's top edge — don't add the bar's height to it.
- **Viewport breakpoints are not content widths**: the page column is about 232px narrower than
  the viewport from `lg` up (64px at `md`), so a grid that needs 1024px of room starts at `xl`.
- **Page width** is one token, `max-w-page` (`--container-page`, 105rem: a 1920px screen less the sidebar), on every catalog and
  library page wrapper: `mx-auto max-w-page px-4 …`. The API's pre-mount summary wears the same
  wrapper (`MAIN_CLASS` in `api/src/handlers/spa/summary.rs`, whose classes must exist in the
  built CSS). Reading, form and single-list pages take a narrower Tailwind step (`max-w-5xl`
  and down).
- **Bottom offset** is one variable, `--app-bottom-offset` (main.css): the tab bar's height
  including the safe-area inset on a phone, `0px` everywhere else. Anything fixed or stuck to
  the viewport's bottom uses `bottom-(--app-bottom-offset)`, and a full-viewport height calc
  subtracts it. A dock that must own the thumb zone (the live scanner's) wears
  `data-replaces-tab-bar`: the tab bar hides and the offset is 0 while it is mounted.
- **Safe areas in the shell**: the header, sidebar and tab bar run to the screen's edges and pad
  themselves (the sidebar column, its overlay and the scanner dock's left offset grow by
  `--safe-left`); the row beside the sidebar clears the right inset, and the page column the left
  one only below `md`, where no sidebar does. The bottom inset is in `--app-bottom-offset` on a
  phone and on the footer from `md`. A strip in the page background backs the status bar, so a
  sticky element stops at `top-safe-*`, never `top-*`.
- **Current page** in every nav surface is `aria-current` from `useNav().currentFor` — `page`
  on the exact page, `true` on the destination a deeper page belongs to — styled with the
  `aria-[current]:` variant.

## Accessibility receipts

Every token pairing was checked when the values were chosen (2026-08); re-run the checks
when changing values:

- **WCAG AA (≥ 4.5:1)** holds for: foreground/muted-foreground on background, card and
  muted; `*-foreground` on every solid fill (primary, success, warning, info,
  destructive-with-white in light); every status/rarity token *as text* on the
  background in both themes; and every accent's `text-primary` in all three roles
  (solid fill, link on background, and on its own `/15` tinted chip).
- **The chart palette passes a CVD validator in both themes** — lightness band, chroma
  floor, adjacent-pair colorblind separation (worst deutan ΔE ≥ 10), normal-vision floor,
  and ≥ 3:1 contrast against the card surface. Hues correspond 1↔2↔… across themes
  (stock shadcn's didn't): 1 ember, 2 teal, 3 violet, 4 gold, 5 blue.
- Because the palette is validated **in token order**, `lifeSeries.ts`'s `SEAT_COLORS`
  takes the tokens in that order — re-shuffling it re-creates adjacent-hue clashes the
  validator ruled out (the old order put violet beside blue: deutan ΔE 1.1,
  indistinguishable).

## Coupled artifacts — change these together

- `web/index.html`: the three `<meta name="theme-color">` values mirror
  `--primary`/`--background`; the inline FOUC script mirrors `stores/theme.ts`
  (`tcglense_theme` key + `.dark` class).
- `web/public/site.webmanifest`: `theme_color` takes one value, so it is index.html's
  media-less fallback — the default pink's light `--primary` as sRGB (`#b9186d`).
- `web/src/components/ui/chart/index.ts` `THEMES` keys off the `.dark` class selector.
- The mana swatch seam (`lib/holdingBreakdown.ts`): its spec pins the `var(--mana-*)`
  names and which keys carry an edge; `MANA_CODES` mirrors the deck composition's
  one-letter keys in `api/src/handlers/decks/analysis/stats.rs` `COLORS` (the hexes there
  are the API's theme-less hint and need not track the tokens). A new mana token needs its
  `@theme inline` `--color-mana-*` line, both theme values and a receipts row above.
- Specs pin status classes (`CardLegalities`, `DeckLegalityBanner`, `ScanMatchPanel`):
  class renames move the specs in lockstep; pure token *value* changes break nothing
  (vitest never computes CSS).
- Dark mode is `.dark` on `<html>` (`@custom-variant dark` in main.css) — changing the
  mechanism touches all of the above plus `theme.spec.ts`.
- The social card `web/public/og-image.png` is a committed render of
  `web/scripts/gen-og-image.mjs`, which writes the dark-theme `--background` /
  `--foreground` and the default accent's `--primary` (both themes) and dark
  `--primary-foreground` as literal `oklch()` values, draws the `favicon.svg` mark, and
  embeds the Bricolage Grotesque + Inter fonts — a change to any of those (or to the
  wordmark or tagline) re-runs the script and commits the new PNG.

## Recurring recipes (today's canon, for consistency — not yet components)

- **Linked tile**: `bg-card hover:border-ring/60 hover:bg-accent/40 rounded-xl border
  p-5 transition-colors` + `bg-muted size-12 rounded-lg` icon well (the ring is the
  accent hue, so hovers tint the border toward the user's accent — that's intended).
- **Section card**: `bg-card rounded-xl border p-4 shadow-sm`.
- **Stat row**: uppercase `text-xs text-muted-foreground` label over
  `font-semibold tabular-nums` value.
- **Sticky frosted bar**: `bg-background/85 top-safe-0 sticky -mx-4 border-b px-4 backdrop-blur`.
- **Safe areas** (notch, home indicator): the page is `viewport-fit=cover`, so anything
  pinned to a viewport edge uses the `*-safe-*` utilities in `main.css` instead of the plain
  ones — `top-safe-2`, `pb-safe-3`, `p-safe` on a full-screen surface. They equal their
  plain twins where there are no insets. Never write `env(safe-area-inset-*)` in a component;
  use the `--safe-*` tokens.
