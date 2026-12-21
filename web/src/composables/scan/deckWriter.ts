import type { Ref } from 'vue'
import { useQueryClient } from '@tanstack/vue-query'
import { getDeck, type Card, type DeckDetail, type DeckSection } from '@/lib/api'
import { useSetDeckCardMutation } from '@/composables/useDecks'
import { automaticDeckSection } from '@/lib/deckCategories'
import { useAuthStore } from '@/stores/auth'
import {
  ScanCommitError,
  scanWriteError,
  type ScanCounts,
  type ScanReceipt,
  type ScanUndoResult,
  type ScanWriter,
} from '@/composables/scan/types'

// The deck scan writer: copies to add to one section of a deck, through the deck page's own
// absolute `PUT …/cards/{id}` mutation (`useSetDeckCardMutation`, whose settle runs
// `invalidateDeck` — the deck, its list, needed/shared/containing reads and the analysis
// family). The section is the deck add box's own choice (`useDeckCardAdder`): `'auto'` files by
// card type through `automaticDeckSection`, and a type with no safe bucket asks for a pick
// rather than guessing; or a section id the user chose.
//
// The PUT is absolute, so each commit and each Undo starts from a fresh read of the deck (never
// a cache a previous write's refetch hasn't reached yet): commit writes "now + added", Undo
// writes "now − added" (floored at zero) — the section's quantity from before the write, unless
// something else changed it since, which Undo leaves alone.

/** `'auto'` (file by type) or a section id as a string — what the section `<select>` binds. */
export type DeckSectionChoice = string

type DeckReceipt = Extract<ScanReceipt, { kind: 'deck' }>

export function resolveDeckSection(
  card: Pick<Card, 'type_line'>,
  choice: DeckSectionChoice,
  sections: DeckSection[],
): DeckSection | null {
  if (choice === 'auto') return automaticDeckSection(card, sections) ?? null
  return sections.find((section) => String(section.id) === choice) ?? null
}

export function useDeckScanWriter(
  game: Ref<string>,
  deckId: Ref<number>,
  section: Ref<DeckSectionChoice>,
  deckName: Ref<string>,
) {
  const setCard = useSetDeckCardMutation()
  const qc = useQueryClient()
  const auth = useAuthStore()

  function fetchDeck(gameSlug: string, id: number): Promise<DeckDetail> {
    return qc.fetchQuery({
      queryKey: ['deck', gameSlug, id],
      queryFn: () => auth.authFetch((token) => getDeck(token, gameSlug, id)),
      staleTime: 0,
      meta: { authed: true },
    })
  }

  function countsIn(deck: DeckDetail, cardId: string, sectionId: number): ScanCounts {
    const row = deck.cards.find((c) => c.card.id === cardId && c.section_id === sectionId)
    return { quantity: row?.quantity ?? 0, foil_quantity: row?.foil_quantity ?? 0 }
  }

  const writer: ScanWriter = {
    mode: 'additive',
    async commit(card: Card, counts: ScanCounts): Promise<DeckReceipt> {
      const gameSlug = game.value
      const id = deckId.value
      let deck: DeckDetail
      try {
        deck = await fetchDeck(gameSlug, id)
      } catch (error) {
        // A gone deck is a refusal with the server's reason, not a connection problem.
        throw scanWriteError(error, "Couldn't read the deck to add the card.")
      }
      const target = resolveDeckSection(card, section.value, deck.sections)
      if (!target) {
        throw new ScanCommitError(
          'needs_section',
          `${deckName.value} has no automatic section for ${card.name} — choose one.`,
        )
      }
      const now = countsIn(deck, card.id, target.id)
      try {
        await setCard.mutateAsync({
          game: gameSlug,
          deckId: id,
          sectionId: target.id,
          id: card.id,
          quantity: now.quantity + counts.quantity,
          foil_quantity: now.foil_quantity + counts.foil_quantity,
        })
      } catch (error) {
        throw scanWriteError(error, "Couldn't add the last card to the deck.")
      }
      return {
        kind: 'deck',
        game: gameSlug,
        deckId: id,
        sectionId: target.id,
        sectionName: target.name,
        cardId: card.id,
        added: { ...counts },
      }
    },
  }

  async function undo(receipt: DeckReceipt): Promise<ScanUndoResult> {
    const deck = await fetchDeck(receipt.game, receipt.deckId)
    const problems: string[] = []
    if (!deck.sections.some((s) => s.id === receipt.sectionId)) {
      return {
        done: true,
        problems: [`The ${receipt.sectionName} section is gone; nothing to undo.`],
      }
    }
    const now = countsIn(deck, receipt.cardId, receipt.sectionId)
    const next = {
      quantity: Math.max(0, now.quantity - receipt.added.quantity),
      foil_quantity: Math.max(0, now.foil_quantity - receipt.added.foil_quantity),
    }
    if (
      now.quantity - next.quantity < receipt.added.quantity ||
      now.foil_quantity - next.foil_quantity < receipt.added.foil_quantity
    ) {
      problems.push(`Some of those copies had already left ${receipt.sectionName}.`)
    }
    if (next.quantity !== now.quantity || next.foil_quantity !== now.foil_quantity) {
      await setCard.mutateAsync({
        game: receipt.game,
        deckId: receipt.deckId,
        sectionId: receipt.sectionId,
        id: receipt.cardId,
        ...next,
      })
    }
    return { done: true, problems }
  }

  return { writer, undo, pending: setCard.isPending }
}
