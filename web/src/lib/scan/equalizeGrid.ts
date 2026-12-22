// Contrast-limited adaptive histogram equalisation (CLAHE) of the 32×32 luma grid a
// fingerprint is computed from. Uneven light, a colour cast or a glare patch bends the
// grid's low frequencies, which is most of what a pHash reads; levelling contrast tile by
// tile undoes much of it.
//
// Applied to the scanner's QUERY only. The reference index stays on the plain hash (its
// images are evenly lit, so equalising them buys nothing and would mean a new
// `algo_version` and refetching every image), and so does everything that compares two
// camera frames with each other.

const SIZE = 32
const TILES = 4
const TILE = SIZE / TILES
const LEVELS = 256
const TILE_PIXELS = TILE * TILE
/** Most pixels of a tile one level may hold; the excess is spread over all levels. The
 * lowest there is: equalise gently, so sensor noise in a flat patch isn't blown up. */
const CLIP = 1

/** The tile's clipped, normalised cumulative histogram: old level → new level. */
function tileCurve(grid: ArrayLike<number>, tileX: number, tileY: number): Uint8Array {
  const histogram = new Int32Array(LEVELS)
  for (let y = 0; y < TILE; y++) {
    for (let x = 0; x < TILE; x++) {
      histogram[grid[(tileY * TILE + y) * SIZE + tileX * TILE + x]!]!++
    }
  }
  let excess = 0
  for (let level = 0; level < LEVELS; level++) {
    if (histogram[level]! > CLIP) {
      excess += histogram[level]! - CLIP
      histogram[level] = CLIP
    }
  }
  if (excess > 0) {
    const step = Math.max(1, Math.floor(LEVELS / excess))
    for (let level = 0; level < LEVELS && excess > 0; level += step, excess--) histogram[level]!++
  }
  const curve = new Uint8Array(LEVELS)
  let below = 0
  for (let level = 0; level < LEVELS; level++) {
    below += histogram[level]!
    curve[level] = Math.min(255, Math.round((below * 255) / TILE_PIXELS))
  }
  return curve
}

/** Equalise a 32×32 grid of integer luma averages (0..255), as OpenCV's CLAHE does with
 * 4×4 tiles (to within a level of rounding): each cell blends the curves of its four nearest tiles. Returns a new grid. */
export function equalizeGrid(grid: ArrayLike<number>): Float64Array {
  const curves: Uint8Array[] = []
  for (let tileY = 0; tileY < TILES; tileY++) {
    for (let tileX = 0; tileX < TILES; tileX++) curves.push(tileCurve(grid, tileX, tileY))
  }
  /** The two tiles a cell sits between along one axis, and how far towards the second. */
  const between = (cell: number) => {
    const at = cell / TILE - 0.5
    const first = Math.floor(at)
    return { a: Math.max(first, 0), b: Math.min(first + 1, TILES - 1), t: at - first }
  }
  const out = new Float64Array(SIZE * SIZE)
  for (let y = 0; y < SIZE; y++) {
    const row = between(y)
    for (let x = 0; x < SIZE; x++) {
      const column = between(x)
      const level = grid[y * SIZE + x]!
      const at = (tileY: number, tileX: number) => curves[tileY * TILES + tileX]![level]!
      const top = at(row.a, column.a) * (1 - column.t) + at(row.a, column.b) * column.t
      const bottom = at(row.b, column.a) * (1 - column.t) + at(row.b, column.b) * column.t
      out[y * SIZE + x] = Math.round(top * (1 - row.t) + bottom * row.t)
    }
  }
  return out
}
