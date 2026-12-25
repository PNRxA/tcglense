// Card-grid display sizes for the catalog browse pages. The user picks a size and
// it persists across sessions (see stores/cardSize), changing how many cards pack
// into each row of the grid — smaller cards mean more per row.

export type CardSize = 'small' | 'medium' | 'large'

export interface CardSizeOption {
  value: CardSize
  label: string
}

/** Offered in the size menu, smallest (densest) first. */
export const CARD_SIZE_OPTIONS: readonly CardSizeOption[] = [
  { value: 'small', label: 'Small' },
  { value: 'medium', label: 'Medium' },
  { value: 'large', label: 'Large' },
]

/** Medium keeps the original grid density, so it's the default. */
export const DEFAULT_CARD_SIZE: CardSize = 'medium'

export function isCardSize(value: unknown): value is CardSize {
  return value === 'small' || value === 'medium' || value === 'large'
}

// Responsive column counts per size, keyed off the same breakpoints the grid has
// always used (medium reproduces the original layout exactly). These are written
// as complete, literal class strings on purpose: Tailwind's scanner only generates
// utilities it can see verbatim in the source, so a computed/interpolated class
// like `grid-cols-${n}` would silently produce no CSS.
//
// The `in-data-filter-column` half applies only inside a BrowseFrame showing its filter
// column (xl and up): the column takes ~250px off the grid, so each size gives up a column
// or two until the window is wide enough to have them back. The `min-[112rem]` steps are for
// `max-w-page` at its full width (a 1920px screen), so tiles gain columns instead of size.
export const CARD_SIZE_GRID_CLASS: Record<CardSize, string> = {
  small:
    'grid-cols-3 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6 xl:grid-cols-8 ' +
    'xl:in-data-filter-column:grid-cols-6 min-[88rem]:in-data-filter-column:grid-cols-7 2xl:in-data-filter-column:grid-cols-8 ' +
    'min-[112rem]:grid-cols-10 min-[112rem]:in-data-filter-column:grid-cols-9',
  medium:
    'grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 ' +
    'xl:in-data-filter-column:grid-cols-5 min-[88rem]:in-data-filter-column:grid-cols-6 ' +
    'min-[112rem]:grid-cols-8 min-[112rem]:in-data-filter-column:grid-cols-7',
  large:
    'grid-cols-2 sm:grid-cols-2 md:grid-cols-3 lg:grid-cols-4 xl:grid-cols-4 ' +
    'xl:in-data-filter-column:grid-cols-3 min-[88rem]:in-data-filter-column:grid-cols-4 ' +
    'min-[112rem]:grid-cols-5 min-[112rem]:in-data-filter-column:grid-cols-5',
}

// The detail-page card sub-sections — a sealed product's "Cards in this product" and a card's
// "Other printings" — render one size larger than the catalog default at every step: both live
// in a narrower main column and list far fewer cards than a full set, so each one gets more
// room. The user's persisted size preference still drives it — here 'small' matches the
// catalog's 'medium' density, 'medium' matches the catalog's 'large', and 'large' goes bigger
// still (fewer columns than the catalog ever uses). Same literal-class rule as
// CARD_SIZE_GRID_CLASS: Tailwind's scanner only emits utilities it sees verbatim in the source.
export const DETAIL_CARD_SIZE_GRID_CLASS: Record<CardSize, string> = {
  small: CARD_SIZE_GRID_CLASS.medium,
  medium: CARD_SIZE_GRID_CLASS.large,
  large: 'grid-cols-1 sm:grid-cols-2 md:grid-cols-2 lg:grid-cols-3 xl:grid-cols-3',
}

// The same sections inside the card detail (its other printings, the sealed products it is in).
// They sit in a zone whose width has nothing to do with the viewport's — a third of the page on
// a desktop, all of it on a tablet, less in the modal — so these count columns off the nearest
// `@container`, which the section must be. Same one-step-larger scale, same literal-class rule.
export const ZONE_CARD_SIZE_GRID_CLASS: Record<CardSize, string> = {
  small: 'grid-cols-2 @sm:grid-cols-3 @xl:grid-cols-4 @3xl:grid-cols-5',
  medium: 'grid-cols-2 @lg:grid-cols-3 @3xl:grid-cols-4',
  large: 'grid-cols-1 @md:grid-cols-2 @3xl:grid-cols-3',
}

// The deck views' section grids (issue #562) have always been one step denser than the
// catalog (small tiles under an ownership badge and a quantity control), so 'medium' here
// reproduces that historical deck layout exactly and small/large step around it. Driven by
// the same persisted preference as every other grid. Same literal-class rule as above:
// Tailwind's scanner only emits utilities it sees verbatim in the source.
// Small holds three columns until ~420px: four columns on a 320px phone leave ~63px
// tiles, too narrow for the deck tiles' fixed-size overlays (count control, legality
// chip) to coexist without overlapping.
export const DECK_CARD_SIZE_GRID_CLASS: Record<CardSize, string> = {
  small:
    'grid-cols-3 min-[420px]:grid-cols-4 sm:grid-cols-5 md:grid-cols-6 lg:grid-cols-8 min-[112rem]:grid-cols-10',
  medium: 'grid-cols-3 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6 min-[112rem]:grid-cols-8',
  large: 'grid-cols-2 sm:grid-cols-3 md:grid-cols-3 lg:grid-cols-4 min-[112rem]:grid-cols-6',
}
