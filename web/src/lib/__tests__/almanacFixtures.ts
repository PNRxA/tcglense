import type { AlmanacMethod, AlmanacYear } from '@/lib/api'

// Shared fixtures for the almanac view-model specs.

export const noColors = {
  white: 0,
  blue: 0,
  black: 0,
  red: 0,
  green: 0,
  multicolor: 0,
  colorless: 0,
}

export function year(y: number, overrides: Partial<AlmanacYear> = {}): AlmanacYear {
  return {
    year: y,
    printings: 10,
    new_printings: 8,
    reprint_printings: 2,
    new_cards: 8,
    lands: 1,
    avg_mana_value: 3,
    colors: { ...noColors, white: 3, blue: 1 },
    creatures_averaged: 4,
    avg_power: 2,
    avg_toughness: 3,
    avg_rules_text_chars: 50,
    avg_keywords: 0.5,
    top_keywords: [],
    sets_released: 1,
    sets_by_type: [{ set_type: 'expansion', sets: 1 }],
    ...overrides,
  }
}

export const method: AlmanacMethod = {
  as_of: '2026-12-16',
  excluded_layouts: ['token', 'art_series'],
  excluded_set_types: ['memorabilia'],
  design_excluded_set_types: ['funny'],
  excluded: {
    folded_variants: 1,
    digital: 2,
    non_english: 3,
    layout: 4,
    set_type: 5,
    undated: 6,
    future: 7,
  },
  printings: 12345,
  cards: 678,
}
