// Which multi-faced layouts carry one image per face — read by the card detail page (one image
// per face). The server's thermal-print renderer mirrors this list
// (`api/src/printers/render/content.rs` `SEPARATE_FACE_IMAGE_LAYOUTS`) for its art crops.

/**
 * Layouts whose faces carry their OWN images (`?face=<n>` on the image proxy). Split / flip /
 * adventure / aftermath also have two faces, but only a single top-level image — those use the
 * one-image path so we don't 404 per face.
 */
export const SEPARATE_FACE_IMAGE_LAYOUTS: readonly string[] = [
  'transform',
  'modal_dfc',
  'double_faced_token',
  'reversible_card',
  'battle',
  'art_series',
]

/** Whether a card's faces each have their own image. */
export function hasFaceImages(card: { faces: readonly unknown[]; layout: string | null }): boolean {
  return card.faces.length >= 2 && SEPARATE_FACE_IMAGE_LAYOUTS.includes(card.layout ?? '')
}
