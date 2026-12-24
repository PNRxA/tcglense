/**
 * The column classes of every grid of set tiles (the catalog, sealed, precon and holdings
 * landings, and their skeleton). As many columns as fit at a tile's readable width, counted off
 * the grid's own width: beside the sidebar that has little to do with the viewport's, so no
 * breakpoints. A literal string, because Tailwind's scanner only emits classes it sees verbatim.
 */
export const SET_TILE_GRID_CLASS =
  'grid items-start gap-3 grid-cols-[repeat(auto-fill,minmax(min(100%,17rem),1fr))]'
