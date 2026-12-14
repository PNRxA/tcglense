import type { PlayCardFace, PlayCardView } from '@/lib/api/play'

/**
 * The faces whose rules text the pinned preview prints.
 *
 * A card whose faces each have their own picture (transform, modal DFC — `back_image`) is
 * read one face at a time: the image is the face that is up, so the text is too. A
 * multi-faced card printed on **one** image — split (Fire // Ice), adventure, flip — shows
 * every half on that picture, and its text has to as well: printing only the face that
 * happens to be "up" left the other half of a split card (or a creature's Adventure)
 * unreadable at any size. Without a `def` (a face-down card someone else controls) there is
 * nothing to print.
 */
export function previewFaces(card: PlayCardView | null | undefined): PlayCardFace[] {
  const def = card?.def
  if (!card || !def) return []
  if (def.faces.length > 1 && !def.back_image) return def.faces
  const face = def.faces[card.face_index] ?? def.faces[0]
  return face ? [face] : []
}
