import { computed, ref, type Ref, type WritableComputedRef } from 'vue'
import { useRouter } from 'vue-router'
import { ApiError, type LeagueMatch, type LeaguePlayer } from '@/lib/api'
import type {
  AttachLeagueMatchBody,
  LeaguePatchBody,
  NewLeagueMatchBody,
  PairRoundBody,
} from '@/lib/api/leagues'
import {
  useAddLeaguePlayerMutation,
  useAttachLeagueMatchMutation,
  useCreateLeagueMatchMutation,
  useDeleteLeagueMatchMutation,
  useDeleteLeagueMutation,
  useLeagueQuery,
  usePairLeagueRoundMutation,
  useRemoveLeaguePlayerMutation,
  useStartLeagueMatchMutation,
  useUpdateLeagueMutation,
  useUpdateLeaguePlayerMutation,
} from '@/composables/useLeagues'
import { errorSentence, isLeagueFinished, type LeaguePlayerForm } from '@/lib/leagues'
import { leaguesPath, lifeSessionPath } from '@/lib/tools'

/** The league page's dialogs — one open at a time. */
export type LeagueDialog =
  | 'settings'
  | 'table'
  | 'attach'
  | 'player'
  | 'delete-match'
  | 'delete-league'

/**
 * The league page's engine: the detail read, every write, and the dialog + error state around
 * them, so `LeagueView.vue` is only layout and the sections stay presentational.
 *
 * Errors go to one of two places. A write made from a dialog reports inside that dialog
 * (`dialogError`, cleared each time a dialog opens) and keeps it open; a one-click write (start,
 * pair, drop, finish) reports in the page's alert (`actionError`). The one refusal handled
 * specially is removing a member who has played — the server's 409 becomes `removeRefusedFor`,
 * and the roster offers "drop" in its place.
 */
export function useLeagueDetail(game: Ref<string>, leagueId: Ref<number>) {
  const router = useRouter()
  const query = useLeagueQuery(game, leagueId)
  const detail = computed(() => query.data.value ?? null)
  const league = computed(() => detail.value?.league ?? null)
  const locked = computed(() => (league.value ? isLeagueFinished(league.value) : false))

  const update = useUpdateLeagueMutation()
  const remove = useDeleteLeagueMutation()
  const addPlayer = useAddLeaguePlayerMutation()
  const updatePlayer = useUpdateLeaguePlayerMutation()
  const removePlayer = useRemoveLeaguePlayerMutation()
  const pair = usePairLeagueRoundMutation()
  const createMatch = useCreateLeagueMatchMutation()
  const attach = useAttachLeagueMatchMutation()
  const deleteMatch = useDeleteLeagueMatchMutation()
  const start = useStartLeagueMatchMutation()
  const writes = [
    update,
    remove,
    addPlayer,
    updatePlayer,
    removePlayer,
    pair,
    createMatch,
    attach,
    deleteMatch,
    start,
  ]
  const busy = computed(() => writes.some((write) => write.isPending.value))

  const actionError = ref<string | null>(null)
  const dialogError = ref<string | null>(null)
  const removeRefusedFor = ref<number | null>(null)

  const dialog = ref<LeagueDialog | null>(null)
  /** The member the player dialog edits (`null` = adding one). */
  const editingPlayer = ref<LeaguePlayer | null>(null)
  /** The match the delete prompt is about. */
  const matchToDelete = ref<LeagueMatch | null>(null)

  function openDialog(kind: LeagueDialog) {
    dialogError.value = null
    dialog.value = kind
  }

  /** A `v-model:open` for one dialog, over the single `dialog` slot. */
  function dialogOpen(kind: LeagueDialog): WritableComputedRef<boolean> {
    return computed({
      get: () => dialog.value === kind,
      set: (open: boolean) => {
        if (open) openDialog(kind)
        else if (dialog.value === kind) dialog.value = null
      },
    })
  }

  function messageOf(error: unknown): string {
    return error instanceof ApiError
      ? errorSentence(error.message)
      : 'Something went wrong. Please retry.'
  }

  /** Run a write, routing a failure to `into`. Resolves whether it succeeded. */
  async function attempt(run: () => Promise<unknown>, into: Ref<string | null>): Promise<boolean> {
    into.value = null
    try {
      await run()
      return true
    } catch (error) {
      into.value = messageOf(error)
      return false
    }
  }

  /** A dialog's write: on success the dialog closes, on failure it stays with the message. */
  async function fromDialog(run: () => Promise<unknown>) {
    if (await attempt(run, dialogError)) dialog.value = null
  }

  const vars = () => ({ game: game.value, leagueId: leagueId.value })

  // ----- League -----

  const saveSettings = (body: LeaguePatchBody) =>
    fromDialog(() => update.mutateAsync({ ...vars(), body }))

  const setStatus = (status: 'active' | 'finished') =>
    attempt(() => update.mutateAsync({ ...vars(), body: { status } }), actionError)

  async function deleteLeague() {
    const target = leaguesPath(game.value)
    dialogError.value = null
    if (await attempt(() => remove.mutateAsync(vars()), dialogError)) {
      dialog.value = null
      await router.push(target)
    }
  }

  // ----- Roster -----

  function addPlayerDialog() {
    editingPlayer.value = null
    openDialog('player')
  }

  function editPlayerDialog(player: LeaguePlayer) {
    editingPlayer.value = player
    openDialog('player')
  }

  function savePlayer(value: LeaguePlayerForm) {
    const editing = editingPlayer.value
    if (!editing) return fromDialog(() => addPlayer.mutateAsync({ ...vars(), body: value }))
    // Both links are sent: one is the new value and the other null, which the API reads as
    // "this one, and not the other" (naming both non-null would be its 422).
    return fromDialog(() =>
      updatePlayer.mutateAsync({ ...vars(), playerId: editing.id, body: value }),
    )
  }

  async function setDropped(player: LeaguePlayer, dropped: boolean) {
    const ok = await attempt(
      () => updatePlayer.mutateAsync({ ...vars(), playerId: player.id, body: { dropped } }),
      actionError,
    )
    if (ok && removeRefusedFor.value === player.id) removeRefusedFor.value = null
  }

  async function removeMember(player: LeaguePlayer) {
    actionError.value = null
    removeRefusedFor.value = null
    try {
      await removePlayer.mutateAsync({ ...vars(), playerId: player.id })
    } catch (error) {
      // 409 = they have sat at a table; the roster offers a drop instead of an error line.
      if (error instanceof ApiError && error.status === 409) removeRefusedFor.value = player.id
      else actionError.value = messageOf(error)
    }
  }

  // ----- Rounds + matches -----

  const pairRound = (body: PairRoundBody) =>
    attempt(() => pair.mutateAsync({ ...vars(), body }), actionError)

  const addTable = (body: NewLeagueMatchBody) =>
    fromDialog(() => createMatch.mutateAsync({ ...vars(), body }))

  const attachGame = (body: AttachLeagueMatchBody) =>
    fromDialog(() => attach.mutateAsync({ ...vars(), body }))

  /** Open the life game for a pending table and go to it. */
  async function startMatch(match: LeagueMatch) {
    actionError.value = null
    try {
      const started = await start.mutateAsync({ ...vars(), matchId: match.id })
      await router.push(lifeSessionPath(game.value, started.session.session.id))
    } catch (error) {
      actionError.value = messageOf(error)
    }
  }

  function askDeleteMatch(match: LeagueMatch) {
    matchToDelete.value = match
    openDialog('delete-match')
  }

  function confirmDeleteMatch() {
    const match = matchToDelete.value
    if (!match) return
    return fromDialog(() => deleteMatch.mutateAsync({ ...vars(), matchId: match.id }))
  }

  return {
    query,
    detail,
    league,
    locked,
    busy,
    actionError,
    dialogError,
    removeRefusedFor,
    editingPlayer,
    matchToDelete,
    openDialog,
    settingsOpen: dialogOpen('settings'),
    tableOpen: dialogOpen('table'),
    attachOpen: dialogOpen('attach'),
    playerOpen: dialogOpen('player'),
    deleteMatchOpen: dialogOpen('delete-match'),
    deleteLeagueOpen: dialogOpen('delete-league'),
    saveSettings,
    finishLeague: () => setStatus('finished'),
    reopenLeague: () => setStatus('active'),
    deleteLeague,
    addPlayerDialog,
    editPlayerDialog,
    savePlayer,
    setDropped,
    removeMember,
    pairRound,
    addTable,
    attachGame,
    startMatch,
    askDeleteMatch,
    confirmDeleteMatch,
  }
}
