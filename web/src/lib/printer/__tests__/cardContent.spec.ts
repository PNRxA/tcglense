import { describe, expect, it } from 'vitest'
import { cardPrintPlan, type PrintableCard } from '../cardContent'

function card(overrides: Partial<PrintableCard> = {}): PrintableCard {
  return {
    id: 'abc',
    name: 'Elf Warrior',
    set_code: 'tmdd',
    collector_number: '11',
    rarity: 'common',
    mana_cost: null,
    type_line: 'Token Creature — Elf Warrior',
    oracle_text: null,
    power: '1',
    toughness: '1',
    loyalty: null,
    layout: 'token',
    has_image: true,
    faces: [],
    ...overrides,
  }
}

const face = (name: string) => ({
  name,
  mana_cost: null,
  type_line: 'Creature',
  oracle_text: 'Text',
  power: '1',
  toughness: '1',
  loyalty: null,
})

describe('cardPrintPlan', () => {
  it('prints a single-faced card as one face with the card art', () => {
    const plan = cardPrintPlan(card())
    expect(plan.faces).toHaveLength(1)
    expect(plan.faces[0]).toMatchObject({ name: 'Elf Warrior', power: '1', art: 0 })
    expect(plan.art).toEqual([{ cardId: 'abc' }])
    expect(plan.footer).toBe('TMDD · #11 · C')
    expect(plan.title).toBe('Elf Warrior')
  })

  it('prints no art for a card without an image', () => {
    const plan = cardPrintPlan(card({ has_image: false }))
    expect(plan.art).toEqual([])
    expect(plan.faces[0]!.art).toBeNull()
  })

  it('gives each face of a double-faced card its own art crop', () => {
    const plan = cardPrintPlan(
      card({ layout: 'transform', faces: [face('Front'), face('Back')], has_image: false }),
    )
    expect(plan.faces.map((f) => [f.name, f.art])).toEqual([
      ['Front', 0],
      ['Back', 1],
    ])
    expect(plan.art).toEqual([
      { cardId: 'abc', face: 0 },
      { cardId: 'abc', face: 1 },
    ])
  })

  it('prints both halves of a split card under its one image', () => {
    const plan = cardPrintPlan(card({ layout: 'split', faces: [face('Fire'), face('Ice')] }))
    expect(plan.faces.map((f) => f.art)).toEqual([0, null])
    expect(plan.art).toEqual([{ cardId: 'abc' }])
  })

  it('treats blank fields as absent', () => {
    const plan = cardPrintPlan(card({ oracle_text: '  ', mana_cost: '' }))
    expect(plan.faces[0]).toMatchObject({ oracleText: null, manaCost: null })
  })
})
