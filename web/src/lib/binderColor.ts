// A binder's cover colour is **data** — the owner picks any `#rrggbb` — so it is the one
// colour in the app applied through an inline `style` rather than a design-system token
// (`docs/design-system.md`). Everything drawn ON a cover (its name, chips, counts) must stay
// readable whatever was picked, so the foreground is derived here from the colour itself:
// whichever of a near-white and a near-black ink has the higher WCAG contrast ratio against it.

/** The server's default cover colour (`DEFAULT_BINDER_COLOR`, a neutral slate). */
export const DEFAULT_BINDER_COLOR = '#64748b'

/** The colour picker's preset swatches — a spread of hues at cover-like depth, plus the
 * default slate and a near-black. Any other `#rrggbb` is still accepted (custom input). */
export const BINDER_COLOR_PRESETS: readonly { value: string; label: string }[] = [
  { value: '#64748b', label: 'Slate' },
  { value: '#1f2937', label: 'Charcoal' },
  { value: '#b91c1c', label: 'Red' },
  { value: '#c2410c', label: 'Orange' },
  { value: '#ca8a04', label: 'Gold' },
  { value: '#15803d', label: 'Green' },
  { value: '#0f766e', label: 'Teal' },
  { value: '#1d4ed8', label: 'Blue' },
  { value: '#6d28d9', label: 'Purple' },
  { value: '#be185d', label: 'Pink' },
  { value: '#f5f5f4', label: 'White' },
]

/** The ink drawn on a light cover. */
export const DARK_INK = '#0f172a'
/** The ink drawn on a dark cover. */
export const LIGHT_INK = '#ffffff'

const HEX_RE = /^#[0-9a-f]{6}$/i

/** Whether `value` is a `#rrggbb` colour the API accepts. */
export function isBinderColor(value: string): boolean {
  return HEX_RE.test(value)
}

/** `value` lowercased when it is a valid `#rrggbb`, else the default cover colour — a
 * renderer never paints an unparseable value. */
export function normalizeBinderColor(value: string | null | undefined): string {
  return value && isBinderColor(value) ? value.toLowerCase() : DEFAULT_BINDER_COLOR
}

function channels(hex: string): [number, number, number] {
  const v = normalizeBinderColor(hex)
  return [1, 3, 5].map((i) => parseInt(v.slice(i, i + 2), 16)) as [number, number, number]
}

/** WCAG relative luminance (0 = black, 1 = white). */
export function relativeLuminance(hex: string): number {
  const [r, g, b] = channels(hex).map((c) => {
    const s = c / 255
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4
  }) as [number, number, number]
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

/** WCAG contrast ratio between two colours (1–21). */
export function contrastRatio(a: string, b: string): number {
  const la = relativeLuminance(a)
  const lb = relativeLuminance(b)
  const [hi, lo] = la > lb ? [la, lb] : [lb, la]
  return (hi + 0.05) / (lo + 0.05)
}

/** The ink (light or dark) that reads best on `cover`. */
export function binderInk(cover: string): string {
  return contrastRatio(cover, LIGHT_INK) >= contrastRatio(cover, DARK_INK) ? LIGHT_INK : DARK_INK
}

/** `hex` mixed toward black (`amount` > 0) or white (`amount` < 0), `|amount|` in 0–1 —
 * the cover's spine and edge shading. */
export function shadeColor(hex: string, amount: number): string {
  const t = Math.max(-1, Math.min(1, amount))
  const target = t > 0 ? 0 : 255
  const mix = Math.abs(t)
  return (
    '#' +
    channels(hex)
      .map((c) =>
        Math.round(c + (target - c) * mix)
          .toString(16)
          .padStart(2, '0'),
      )
      .join('')
  )
}

/** The inline style a cover surface takes: its colour, the derived ink, and the spine shade
 * as a CSS variable (`--binder-spine`) for a child to use. */
export function binderCoverStyle(color: string): Record<string, string> {
  const cover = normalizeBinderColor(color)
  return {
    backgroundColor: cover,
    color: binderInk(cover),
    '--binder-spine': shadeColor(cover, 0.3),
  }
}
