import { hasFaceImages } from '@/lib/cardFaces'

// What of a card goes on paper — pure: a `Card` (or `CardDetail`) in, a print plan out.
//
// The print is NOT a shrunken card image (a whole card at 384 dots turns its rules text to
// mush); it's the card re-set for a 48 mm strip: name + cost, the art crop dithered, type line,
// rules text, P/T or loyalty, and a set/collector line. Every face of a multi-faced card prints,
// one after the other. Flavour text is left off — paper is the scarce resource, and the
// tokens this is mostly for rarely carry any worth the extra length.

/** The slice of a card the print reads (structural, so a test needn't build a whole printing). */
export interface PrintableCard {
  id: string
  name: string
  set_code: string
  collector_number: string
  rarity: string | null
  mana_cost: string | null
  type_line: string | null
  oracle_text: string | null
  power: string | null
  toughness: string | null
  loyalty: string | null
  layout: string | null
  has_image: boolean
  faces: {
    name: string | null
    mana_cost: string | null
    type_line: string | null
    oracle_text: string | null
    power: string | null
    toughness: string | null
    loyalty: string | null
  }[]
}

/** One face as printed. `art` indexes `PrintPlan.art` (null = no art above this face's type). */
export interface PrintFace {
  name: string
  manaCost: string | null
  typeLine: string | null
  oracleText: string | null
  power: string | null
  toughness: string | null
  loyalty: string | null
  art: number | null
}

/** An image to fetch for the print: the card's (face undefined) or one face's art crop. */
export interface ArtSource {
  cardId: string
  face?: number
}

export interface PrintPlan {
  faces: PrintFace[]
  art: ArtSource[]
  /** The small line at the bottom: set code, collector number, rarity initial. */
  footer: string
  /** The job title the queue shows. */
  title: string
}

const RARITY_INITIAL: Readonly<Record<string, string>> = {
  common: 'C',
  uncommon: 'U',
  rare: 'R',
  mythic: 'M',
  special: 'S',
  bonus: 'B',
}

function nonEmpty(value: string | null | undefined): string | null {
  return value && value.trim() ? value : null
}

/** Build the print plan for a card. */
export function cardPrintPlan(card: PrintableCard): PrintPlan {
  const separate = hasFaceImages(card)
  const art: ArtSource[] = []
  let faces: PrintFace[]
  if (card.faces.length >= 2) {
    faces = card.faces.map((face, index) => {
      let slot: number | null = null
      if (separate) {
        slot = art.length
        art.push({ cardId: card.id, face: index })
      } else if (index === 0 && card.has_image) {
        slot = art.length
        art.push({ cardId: card.id })
      }
      return {
        name: nonEmpty(face.name) ?? card.name,
        manaCost: nonEmpty(face.mana_cost),
        typeLine: nonEmpty(face.type_line),
        oracleText: nonEmpty(face.oracle_text),
        power: nonEmpty(face.power),
        toughness: nonEmpty(face.toughness),
        loyalty: nonEmpty(face.loyalty),
        art: slot,
      }
    })
  } else {
    if (card.has_image) art.push({ cardId: card.id })
    faces = [
      {
        name: card.name,
        manaCost: nonEmpty(card.mana_cost),
        typeLine: nonEmpty(card.type_line),
        oracleText: nonEmpty(card.oracle_text),
        power: nonEmpty(card.power),
        toughness: nonEmpty(card.toughness),
        loyalty: nonEmpty(card.loyalty),
        art: card.has_image ? 0 : null,
      },
    ]
  }
  const rarity = RARITY_INITIAL[card.rarity ?? '']
  const footer = [
    card.set_code.toUpperCase(),
    `#${card.collector_number}`,
    ...(rarity ? [rarity] : []),
  ].join(' · ')
  return { faces, art, footer, title: card.name.slice(0, 100) }
}
