import { describe, expect, it } from 'vitest'
import { equalizeGrid } from '../equalizeGrid'

const gridOf = (level: (x: number, y: number) => number) =>
  Float64Array.from({ length: 1024 }, (_, i) => level(i % 32, Math.floor(i / 32)))

describe('equalizeGrid', () => {
  it('leaves its input alone and stays within 0..255 integers', () => {
    const grid = gridOf((x, y) => (x * 37 + y * 91) % 256)
    const before = grid.slice()
    const out = equalizeGrid(grid)
    expect(grid).toEqual(before)
    expect(out).toHaveLength(1024)
    expect(out.every((v) => Number.isInteger(v) && v >= 0 && v <= 255)).toBe(true)
  })

  it('keeps a tile-wide order of levels', () => {
    const out = equalizeGrid(gridOf((x) => x * 8))
    for (let x = 1; x < 4; x++) expect(out[x]).toBeGreaterThan(out[x - 1]!)
  })

  it('stretches a flat, low-contrast picture much further than it was', () => {
    const range = (grid: Float64Array) => Math.max(...grid) - Math.min(...grid)
    const dim = gridOf((x, y) => 100 + (((x * 7 + y * 13) % 32) >> 1))
    expect(range(dim)).toBeLessThan(16)
    expect(range(equalizeGrid(dim))).toBeGreaterThan(48)
  })

  it('evens out a light that falls off across the card', () => {
    const texture = (x: number, y: number) => ((x * 7 + y * 13) % 32) * 4
    const mean = (grid: Float64Array, from: number) =>
      grid.filter((_, i) => i % 32 >= from && i % 32 < from + 8).reduce((a, b) => a + b, 0) / 256
    const lit = gridOf((x, y) => Math.floor((60 + texture(x, y)) * (1 - x / 45)))
    const gap = (grid: Float64Array) => mean(grid, 0) - mean(grid, 24)
    expect(gap(equalizeGrid(lit))).toBeLessThan(gap(lit) * 0.75)
  })
})
