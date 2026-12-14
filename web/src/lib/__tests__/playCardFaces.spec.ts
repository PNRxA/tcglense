import { describe, expect, it } from 'vitest'
import { previewFaces } from '@/lib/playCardFaces'
import type { PlayCardFace, PlayCardView } from '@/lib/api/play'

function playFace(name: string, oracle: string): PlayCardFace {
  return {
    name,
    mana_cost: null,
    type_line: null,
    oracle_text: oracle,
    power: null,
    toughness: null,
    loyalty: null,
  }
}

describe('previewFaces', () => {
  function view(faces: PlayCardFace[], backImage: boolean, faceIndex = 0): PlayCardView {
    return {
      id: 1,
      def: {
        card_id: 'abc',
        game: 'mtg',
        name: faces.map((f) => f.name).join(' // '),
        faces,
        back_image: backImage,
        has_image: true,
        colors: [],
        cmc: null,
        is_commander: false,
        is_token: false,
        is_companion: false,
        is_sideboard: false,
      },
      owner: 1,
      controller: 1,
      zone: 'battlefield',
      tapped: false,
      face_down: false,
      face_index: faceIndex,
      revealed: false,
      shown_to: [],
      counters: {},
      x: 0.5,
      y: 0.5,
      attached_to: null,
      power_toughness: null,
      commander_casts: 0,
      visible_to: null,
    }
  }

  it('prints both halves of a one-image split card', () => {
    const faces = [playFace('Fire', 'Fire deals 2 damage'), playFace('Ice', 'Tap target')]
    expect(previewFaces(view(faces, false)).map((f) => f.name)).toEqual(['Fire', 'Ice'])
  })

  it('prints only the face that is up of a card with two images', () => {
    const faces = [playFace('Delver', 'Upkeep'), playFace('Aberration', 'Flying')]
    expect(previewFaces(view(faces, true, 1)).map((f) => f.name)).toEqual(['Aberration'])
  })

  it('prints nothing for a hidden card', () => {
    expect(previewFaces({ ...view([playFace('A', 'a')], false), def: null })).toEqual([])
  })
})
