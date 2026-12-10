import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/vue-query'
import { ref, type MaybeRefOrGetter, type Ref } from 'vue'
import {
  addDeckToCollection,
  addPublicDeckToCollection,
  changeDeckCardPrinting,
  copyDeck,
  copyPublicDeck,
  createDeck,
  createFolder,
  createSection,
  deckFromOpening,
  deleteDeck,
  deleteFolder,
  deleteSection,
  getDeck,
  getDeckDiff,
  getDecks,
  getDecksContaining,
  getFolders,
  getNeededCards,
  getPublicDeck,
  getPublicDecks,
  importDeck,
  moveDeckCard,
  moveDeckToFolder,
  reorderSections,
  setDeckCard,
  setDeckVisibility,
  updateDeck,
  updateFolder,
  updateSection,
  type NeedDemand,
  type NeedMode,
} from '@/lib/api/decks'
import type {
  ApiError,
  CardDeckRef,
  CollectionAddSummary,
  CollectionQuantities,
  CreateDeckRequest,
  Deck,
  DeckDetail,
  DeckDiff,
  DeckFolder,
  DeckFromOpeningRequest,
  DeckFromOpeningResponse,
  DeckImportRequest,
  DeckImportResponse,
  DeckSection,
  DeckVisibility,
  NeededCards,
  UpdateDeckRequest,
} from '@/lib/api'
import { invalidateDeckAnalysis } from '@/composables/useDeckAnalysis'
import { invalidateCollectionData } from '@/composables/useCollection'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'
import { useAuthStore } from '@/stores/auth'

// ---------- Deck query + mutation composables (issue #363) ----------
//
// Decks are a per-user *container* surface — many decks per game, each with sections and
// cards — so they don't fit the collection/wish-list `makeHoldingQueries` factory (which
// bakes in one implicit list per game). They live beside it, mirroring its idioms: every
// key family head-starts with `deck`/`decks` so `useAuthCacheReset` wipes them on an
// identity change, and reactive params (a deck id) go INSIDE the query key as refs. As in
// `holdingQueries.ts`, each option object is an intermediate variable (with explicitly
// typed callbacks) so TanStack's deeply-reactive types don't trip excess-property checks
// through the `useAuthed*` wrappers.

// ----- Reads -----

/** The signed-in user's decks for a game, newest edit first. `enabled` gates the read on
 * top of the signed-in gate `useAuthedQuery` always applies — the homepage search reads
 * this same `['decks', game]` entry, but only once there is a term to filter it by. */
export function useDecksQuery(game: Ref<string>, enabled?: MaybeRefOrGetter<boolean>) {
  const options = {
    queryKey: ['decks', game],
    queryFn: (token: string) => getDecks(token, game.value),
    enabled,
  }
  return useAuthedQuery<{ data: Deck[] }>(options)
}

/** Cards the caller's decks collectively need beyond their collection (issue #499), or —
 * with a `deckId` — what one deck still needs to be finished and what that costs (issue
 * #675). `mode`, `deckId` and `demand` (issue #762: every deck at once, or only the hungriest
 * deck for a player who moves cards) are refs inside the key, so flipping any of them
 * refetches; the family still shares the `['deck-needed', game]` prefix every invalidation
 * targets. */
export function useNeededCardsQuery(
  game: Ref<string>,
  mode: Ref<NeedMode>,
  deckId: Ref<number | null> = ref(null),
  demand: Ref<NeedDemand> = ref('sum'),
  enabled?: MaybeRefOrGetter<boolean>,
) {
  const options = {
    queryKey: ['deck-needed', game, mode, deckId, demand],
    queryFn: (token: string) =>
      getNeededCards(token, game.value, mode.value, deckId.value, demand.value),
    enabled,
    // Derived from both deck contents AND collection supply. Deck edits invalidate it
    // (via invalidateDeck); collection edits happen on other pages, so revalidate on every
    // mount rather than couple the shared collection engine to this decks-only view.
    staleTime: 0,
  }
  return useAuthedQuery<NeededCards>(options)
}

/** The caller's decks containing a card — any printing of it — for the card page's
 * "in your decks" panel. `id` is a ref inside the key, so card-to-card navigation
 * refetches; deck writes invalidate the family via `invalidateDeck`. */
export function useDecksContainingQuery(game: Ref<string>, id: Ref<string>) {
  const options = {
    queryKey: ['deck-containing', game, id],
    queryFn: (token: string) => getDecksContaining(token, game.value, id.value),
  }
  return useAuthedQuery<{ data: CardDeckRef[] }>(options)
}

/** The full detail of one deck. `deckId` is a ref inside the key, so navigating between
 * decks refetches. */
export function useDeckQuery(game: Ref<string>, deckId: Ref<number>, enabled?: Ref<boolean>) {
  const options = {
    queryKey: ['deck', game, deckId],
    queryFn: (token: string) => getDeck(token, game.value, deckId.value),
    enabled,
  }
  return useAuthedQuery<DeckDetail>(options)
}

/** What changed between two of the caller's decks (issue #674). Both ids are refs inside
 * the key, so picking another deck to compare with refetches; `enabled` gates the read on
 * a deck having been picked at all. Deck writes invalidate the family via `invalidateDeck`
 * — a diff is derived from both decks' cards, so an edit to either side must refresh it. */
export function useDeckDiffQuery(
  game: Ref<string>,
  deckId: Ref<number>,
  otherId: Ref<number>,
  enabled?: MaybeRefOrGetter<boolean>,
) {
  const options = {
    queryKey: ['deck-diff', game, deckId, otherId],
    queryFn: (token: string) => getDeckDiff(token, game.value, deckId.value, otherId.value),
    enabled,
  }
  return useAuthedQuery<DeckDiff>(options)
}

/** The user's deck folders for a game. */
export function useFoldersQuery(game: Ref<string>) {
  const options = {
    queryKey: ['deck-folders', game],
    queryFn: (token: string) => getFolders(token, game.value),
  }
  return useAuthedQuery<{ data: DeckFolder[] }>(options)
}

// ----- Public reads (unauthenticated, handle-addressed) -----

/** A user's public decks, by handle. Plain `useQuery` (token-less, CDN-cacheable);
 * `retry: false` so a 404 (unknown handle / nothing public) is terminal. */
export function usePublicDecksQuery(handle: Ref<string>) {
  return useQuery<{ data: Deck[] }, ApiError>({
    queryKey: ['public-decks', handle],
    queryFn: () => getPublicDecks(handle.value),
    retry: false,
  })
}

/** One public deck's full detail, by handle + deck id. */
export function usePublicDeckQuery(handle: Ref<string>, deckId: Ref<number>) {
  return useQuery<DeckDetail, ApiError>({
    queryKey: ['public-deck', handle, deckId],
    queryFn: () => getPublicDeck(handle.value, deckId.value),
    retry: false,
  })
}

// ----- Invalidation -----

/** Refresh a single deck's detail plus the deck list (its card count / metadata may have
 * changed) after a write. */
export function invalidateDeck(qc: QueryClient, game: string, deckId?: number) {
  if (deckId !== undefined) qc.invalidateQueries({ queryKey: ['deck', game, deckId] })
  qc.invalidateQueries({ queryKey: ['decks', game] })
  // A deck's card list feeds the "cards needed" shopping list, so refresh it too.
  qc.invalidateQueries({ queryKey: ['deck-needed', game] })
  // …and the shared-cards read (issue #762) and the deck page's contended-copy markers it
  // feeds: which decks fight over a held card is the decks' demand against the collection.
  qc.invalidateQueries({ queryKey: ['deck-shared', game] })
  // …and the card pages' "in your decks" panels, which read the same containment.
  qc.invalidateQueries({ queryKey: ['deck-containing', game] })
  // …and every diff for the game: a diff reads two decks, and the edited one may be the
  // *other* side of a comparison open on a different deck's page, so the whole family goes.
  qc.invalidateQueries({ queryKey: ['deck-diff', game] })
  // …and every "what changed since this snapshot" (issue #764): its other side is the deck
  // now, so any write to the deck moves it.
  qc.invalidateQueries({ queryKey: ['deck-snapshot-diff', game] })
  // …and the server-side analysis (issue #596), whose keys are their own family and would
  // otherwise leave the page showing last edit's curve, verdict, and sample hand.
  invalidateDeckAnalysis(qc, game, deckId)
}

/** Refresh everything that reads the collection after a deck or precon was added to it: the
 * whole collection family (grid, summary, per-card entries, the owned-count badges the deck
 * page overlays on its tiles, value history, movers) plus the "cards needed" list, which
 * subtracts the collection from the decks' demand. The deck itself is unchanged, so its own
 * detail is not touched. Shared with `usePrecons`' twin mutation so both invalidate alike. */
export function invalidateAfterCollectionAdd(qc: QueryClient, game: string) {
  invalidateCollectionData(qc, game)
  qc.invalidateQueries({ queryKey: ['deck-needed', game] })
}

// ----- Mutation variable shapes -----

export interface CreateDeckVars {
  game: string
  body: CreateDeckRequest
}
export interface ImportDeckVars {
  game: string
  body: DeckImportRequest
}
export interface DeckFromOpeningVars {
  game: string
  body: DeckFromOpeningRequest
}
export interface CopyPublicDeckVars {
  handle: string
  deckId: number
}
export interface CopyDeckVars {
  game: string
  deckId: number
}
export interface AddDeckToCollectionVars {
  game: string
  deckId: number
}
export interface AddPublicDeckToCollectionVars {
  handle: string
  deckId: number
  /** The source deck's game — the write is handle-addressed, but the collection family to
   * refresh is per game, and the caller already holds it on the loaded deck. */
  game: string
}
export interface UpdateDeckVars {
  game: string
  deckId: number
  body: UpdateDeckRequest
}
export interface DeckIdVars {
  game: string
  deckId: number
}
export interface MoveFolderVars {
  game: string
  deckId: number
  folderId: number | null
}
export interface DeckVisibilityVars {
  game: string
  deckId: number
  public: boolean
}
export interface FolderCreateVars {
  game: string
  name: string
}
export interface FolderUpdateVars {
  game: string
  folderId: number
  name: string
}
export interface FolderIdVars {
  game: string
  folderId: number
}
export interface SectionCreateVars {
  game: string
  deckId: number
  name: string
  isMaybeboard?: boolean
}
export interface SectionUpdateVars {
  game: string
  deckId: number
  sectionId: number
  name?: string
  position?: number
  isMaybeboard?: boolean
}
export interface SectionIdVars {
  game: string
  deckId: number
  sectionId: number
}
export interface ReorderSectionsVars {
  game: string
  deckId: number
  sectionIds: number[]
}
export interface SetDeckCardVars {
  game: string
  deckId: number
  sectionId: number
  id: string
  quantity: number
  foil_quantity: number
}
export interface MoveDeckCardVars {
  game: string
  deckId: number
  id: string
  fromSectionId: number
  toSectionId: number
}
export interface ChangeDeckCardPrintingVars {
  game: string
  deckId: number
  id: string
  newCardId: string
  sectionId: number
}
/** One row of a batched printing swap: the printing held, the section it sits in, and the
 * printing to hold instead. */
export interface PrintingSwap {
  id: string
  sectionId: number
  newCardId: string
}
export interface ChangeDeckCardPrintingsVars {
  game: string
  deckId: number
  swaps: PrintingSwap[]
}
/** What a batched swap reports back: how many rows were swapped before it stopped. */
export interface PrintingSwapsResult {
  swapped: number
}

// ----- Deck mutations -----

export function useCreateDeckMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: CreateDeckVars) => createDeck(token, vars.game, vars.body),
    onSettled: (_d: DeckDetail | undefined, _e: ApiError | null, vars: CreateDeckVars) =>
      invalidateDeck(qc, vars.game),
  }
  return useAuthedMutation<DeckDetail, CreateDeckVars>(options)
}

export function useImportDeckMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: ImportDeckVars) => importDeck(token, vars.game, vars.body),
    onSettled: (_d: DeckImportResponse | undefined, _e: ApiError | null, vars: ImportDeckVars) =>
      invalidateDeck(qc, vars.game, _d?.deck.id),
  }
  return useAuthedMutation<DeckImportResponse, ImportDeckVars>(options)
}

/** Save a simulated sealed opening as a new deck (issue #763). The deck is new, so the deck
 * list refreshes; nothing touches the collection, so nothing else does. */
export function useDeckFromOpeningMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: DeckFromOpeningVars) =>
      deckFromOpening(token, vars.game, vars.body),
    onSettled: (
      d: DeckFromOpeningResponse | undefined,
      _e: ApiError | null,
      vars: DeckFromOpeningVars,
    ) => invalidateDeck(qc, vars.game, d?.deck.id),
  }
  return useAuthedMutation<DeckFromOpeningResponse, DeckFromOpeningVars>(options)
}

/** Copy a public deck into the caller's own decks (issue #502). The source is handle-addressed
 * (cross-game), so the copy's game is only known from the response — refresh that game's deck
 * list off the returned detail. */
export function useCopyPublicDeckMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: CopyPublicDeckVars) =>
      copyPublicDeck(token, vars.handle, vars.deckId),
    onSettled: (d: DeckDetail | undefined, _e: ApiError | null, _vars: CopyPublicDeckVars) => {
      if (d) invalidateDeck(qc, d.game)
    },
  }
  return useAuthedMutation<DeckDetail, CopyPublicDeckVars>(options)
}

/** Duplicate one of the caller's own decks (issue #674). The copy is a new deck in the same
 * game (and folder), so the deck list — and, since it lands in a folder, the folder counts —
 * refresh off the returned header. */
export function useCopyDeckMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: CopyDeckVars) => copyDeck(token, vars.game, vars.deckId),
    onSettled: (_d: Deck | undefined, _e: ApiError | null, vars: CopyDeckVars) => {
      invalidateDeck(qc, vars.game)
      qc.invalidateQueries({ queryKey: ['deck-folders', vars.game] })
    },
  }
  return useAuthedMutation<Deck, CopyDeckVars>(options)
}

/** Add a deck's cards to the caller's collection, on top of what they own ("I bought this").
 * Additive and not idempotent — the button confirms before calling it. */
export function useAddDeckToCollectionMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: AddDeckToCollectionVars) =>
      addDeckToCollection(token, vars.game, vars.deckId),
    onSettled: (
      _d: CollectionAddSummary | undefined,
      _e: ApiError | null,
      vars: AddDeckToCollectionVars,
    ) => invalidateAfterCollectionAdd(qc, vars.game),
  }
  return useAuthedMutation<CollectionAddSummary, AddDeckToCollectionVars>(options)
}

/** Add someone's public deck to the caller's collection ("I bought the singles"). Additive
 * and not idempotent, like the owner-deck twin — the button confirms first. */
export function useAddPublicDeckToCollectionMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: AddPublicDeckToCollectionVars) =>
      addPublicDeckToCollection(token, vars.handle, vars.deckId),
    onSettled: (
      _d: CollectionAddSummary | undefined,
      _e: ApiError | null,
      vars: AddPublicDeckToCollectionVars,
    ) => invalidateAfterCollectionAdd(qc, vars.game),
  }
  return useAuthedMutation<CollectionAddSummary, AddPublicDeckToCollectionVars>(options)
}

export function useUpdateDeckMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: UpdateDeckVars) =>
      updateDeck(token, vars.game, vars.deckId, vars.body),
    onSettled: (_d: Deck | undefined, _e: ApiError | null, vars: UpdateDeckVars) =>
      invalidateDeck(qc, vars.game, vars.deckId),
  }
  return useAuthedMutation<Deck, UpdateDeckVars>(options)
}

export function useDeleteDeckMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: DeckIdVars) => deleteDeck(token, vars.game, vars.deckId),
    onSettled: (_d: void | undefined, _e: ApiError | null, vars: DeckIdVars) =>
      invalidateDeck(qc, vars.game, vars.deckId),
  }
  return useAuthedMutation<void, DeckIdVars>(options)
}

export function useMoveDeckToFolderMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: MoveFolderVars) =>
      moveDeckToFolder(token, vars.game, vars.deckId, vars.folderId),
    onSettled: (_d: Deck | undefined, _e: ApiError | null, vars: MoveFolderVars) => {
      invalidateDeck(qc, vars.game, vars.deckId)
      qc.invalidateQueries({ queryKey: ['deck-folders', vars.game] })
    },
  }
  return useAuthedMutation<Deck, MoveFolderVars>(options)
}

export function useSetDeckVisibilityMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: DeckVisibilityVars) =>
      setDeckVisibility(token, vars.game, vars.deckId, vars.public),
    onSettled: (_d: DeckVisibility | undefined, _e: ApiError | null, vars: DeckVisibilityVars) =>
      invalidateDeck(qc, vars.game, vars.deckId),
  }
  return useAuthedMutation<DeckVisibility, DeckVisibilityVars>(options)
}

// ----- Folder mutations -----

export function useCreateFolderMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: FolderCreateVars) =>
      createFolder(token, vars.game, vars.name),
    onSettled: (_d: DeckFolder | undefined, _e: ApiError | null, vars: FolderCreateVars) =>
      qc.invalidateQueries({ queryKey: ['deck-folders', vars.game] }),
  }
  return useAuthedMutation<DeckFolder, FolderCreateVars>(options)
}

export function useUpdateFolderMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: FolderUpdateVars) =>
      updateFolder(token, vars.game, vars.folderId, vars.name),
    onSettled: (_d: DeckFolder | undefined, _e: ApiError | null, vars: FolderUpdateVars) => {
      qc.invalidateQueries({ queryKey: ['deck-folders', vars.game] })
      // A folder-scoped shared-cards read names its folder.
      qc.invalidateQueries({ queryKey: ['deck-shared', vars.game] })
    },
  }
  return useAuthedMutation<DeckFolder, FolderUpdateVars>(options)
}

export function useDeleteFolderMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: FolderIdVars) =>
      deleteFolder(token, vars.game, vars.folderId),
    onSettled: (_d: void | undefined, _e: ApiError | null, vars: FolderIdVars) => {
      // Deleting a folder ungroups its decks, so the deck list changes too — and so does a
      // shared-cards read scoped to that folder.
      qc.invalidateQueries({ queryKey: ['deck-folders', vars.game] })
      qc.invalidateQueries({ queryKey: ['decks', vars.game] })
      qc.invalidateQueries({ queryKey: ['deck-shared', vars.game] })
    },
  }
  return useAuthedMutation<void, FolderIdVars>(options)
}

// ----- Section mutations (all refresh the owning deck's detail) -----

export function useCreateSectionMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: SectionCreateVars) =>
      createSection(token, vars.game, vars.deckId, vars.name, vars.isMaybeboard),
    onSettled: (_d: DeckSection | undefined, _e: ApiError | null, vars: SectionCreateVars) =>
      invalidateDeck(qc, vars.game, vars.deckId),
  }
  return useAuthedMutation<DeckSection, SectionCreateVars>(options)
}

export function useUpdateSectionMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: SectionUpdateVars) =>
      updateSection(token, vars.game, vars.deckId, vars.sectionId, {
        name: vars.name,
        position: vars.position,
        is_maybeboard: vars.isMaybeboard,
      }),
    onSettled: (_d: DeckSection | undefined, _e: ApiError | null, vars: SectionUpdateVars) =>
      invalidateDeck(qc, vars.game, vars.deckId),
  }
  return useAuthedMutation<DeckSection, SectionUpdateVars>(options)
}

export function useDeleteSectionMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: SectionIdVars) =>
      deleteSection(token, vars.game, vars.deckId, vars.sectionId),
    onSettled: (_d: void | undefined, _e: ApiError | null, vars: SectionIdVars) =>
      invalidateDeck(qc, vars.game, vars.deckId),
  }
  return useAuthedMutation<void, SectionIdVars>(options)
}

export function useReorderSectionsMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: ReorderSectionsVars) =>
      reorderSections(token, vars.game, vars.deckId, vars.sectionIds),
    onSettled: (
      _d: { data: DeckSection[] } | undefined,
      _e: ApiError | null,
      vars: ReorderSectionsVars,
    ) => invalidateDeck(qc, vars.game, vars.deckId),
  }
  return useAuthedMutation<{ data: DeckSection[] }, ReorderSectionsVars>(options)
}

// ----- Deck-card mutations -----

/** Set a card's absolute counts within a section (both zero removes it there), then
 * refresh the deck. Drives the deck-card quantity control (via the editor's `saveFn`). */
export function useSetDeckCardMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: SetDeckCardVars) =>
      setDeckCard(token, vars.game, vars.deckId, vars.id, {
        quantity: vars.quantity,
        foil_quantity: vars.foil_quantity,
        section_id: vars.sectionId,
      }),
    onSettled: (_d: CollectionQuantities | undefined, _e: ApiError | null, vars: SetDeckCardVars) =>
      invalidateDeck(qc, vars.game, vars.deckId),
  }
  return useAuthedMutation<CollectionQuantities, SetDeckCardVars>(options)
}

/** Move a card between two of the deck's sections. */
export function useMoveDeckCardMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: MoveDeckCardVars) =>
      moveDeckCard(token, vars.game, vars.deckId, vars.id, vars.fromSectionId, vars.toSectionId),
    onSettled: (
      _d: CollectionQuantities | undefined,
      _e: ApiError | null,
      vars: MoveDeckCardVars,
    ) => invalidateDeck(qc, vars.game, vars.deckId),
  }
  return useAuthedMutation<CollectionQuantities, MoveDeckCardVars>(options)
}

/** Swap a deck card to another printing without exposing a delete-then-add gap. */
export function useChangeDeckCardPrintingMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: ChangeDeckCardPrintingVars) =>
      changeDeckCardPrinting(token, vars.game, vars.deckId, vars.id, {
        new_card_id: vars.newCardId,
        section_id: vars.sectionId,
      }),
    onSettled: (
      _d: CollectionQuantities | undefined,
      _e: ApiError | null,
      vars: ChangeDeckCardPrintingVars,
    ) => invalidateDeck(qc, vars.game, vars.deckId),
  }
  return useAuthedMutation<CollectionQuantities, ChangeDeckCardPrintingVars>(options)
}

/** Swap many rows to other printings in one go — the pricing panel's "swap all" (issue
 * #672). Deliberately the SAME per-row write as `useChangeDeckCardPrintingMutation`, run
 * sequentially (the server serialises every card write of a deck through its deck row
 * anyway), rather than a new bulk endpoint: one write path, one "same gameplay card" check,
 * one place where counts merge. The deck is invalidated ONCE when the batch settles instead
 * of once per row, so a 60-row swap doesn't refetch the deck 60 times. A row that fails
 * stops the batch — every row before it is already committed and stays — and the error
 * carries on to the caller.
 *
 * NOT built on `useAuthedMutation`: that wraps the whole `mutationFn` in one `authFetch`,
 * whose 401 retry re-runs the function from the top. Safe for a single request (a 401 means
 * it was rejected, not applied), wrong for a loop — a token expiring at row k would replay
 * rows 0..k-1, which are already swapped away and now 404 as "card not in that section".
 * So the auth boundary sits INSIDE the loop, per row: a rejected row is the only row
 * retried, and a committed one is never re-sent (the life counter's no-retry stance, kept
 * for the same reason). */
export function useChangeDeckCardPrintingsMutation() {
  const qc = useQueryClient()
  const auth = useAuthStore()
  return useMutation<PrintingSwapsResult, ApiError, ChangeDeckCardPrintingsVars>({
    mutationFn: async (vars) => {
      let swapped = 0
      for (const swap of vars.swaps) {
        await auth.authFetch((token) =>
          changeDeckCardPrinting(token, vars.game, vars.deckId, swap.id, {
            new_card_id: swap.newCardId,
            section_id: swap.sectionId,
          }),
        )
        swapped += 1
      }
      return { swapped }
    },
    onSettled: (_d, _e, vars) => invalidateDeck(qc, vars.game, vars.deckId),
  })
}
