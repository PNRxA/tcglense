import { computed, toValue, type ComputedRef, type MaybeRefOrGetter, type Ref } from 'vue'
import { useQueryClient, type QueryClient, type QueryKey } from '@tanstack/vue-query'
import type { ApiError, PairedDeviceApi, PairingPreview } from '@/lib/api'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'

export interface ApproveDevicePairingVars {
  code: string
  name: string
}

export interface RenameDeviceVars {
  id: number
  name: string
}

/** What the shared rename dialog needs from a kind's rename mutation. */
export interface RenameDeviceMutation {
  mutateAsync: (vars: RenameDeviceVars) => Promise<unknown>
  isPending: Readonly<Ref<boolean>>
}

/** What the shared unpair dialog needs from a kind's unpair mutation. */
export interface UnpairDeviceMutation {
  mutateAsync: (id: number) => Promise<unknown>
  isPending: Readonly<Ref<boolean>>
}

/** What a device kind plugs into the shared query factory. */
export interface PairedDeviceQueriesKind<Device> {
  /** The key of its device list (and the head of everything under it). */
  listKey: QueryKey
  /** The key head of its pairing previews; the code follows. */
  pairingKey: string
  /** Whether the server serves this kind's routes (off = no request is ever made). */
  useEnabled: () => ComputedRef<boolean>
  api: PairedDeviceApi<Device>
  /** Extra cache cleanup once a device is unpaired. */
  afterUnpair?: (qc: QueryClient, id: number) => void
}

// The pairing preview, approve, rename and unpair hooks every paired-device kind has (printers,
// life counters, card displays) — the query-side twin of `makePairedDeviceApi`. Option objects
// are intermediate variables, as in `useAlerts`, so the `useAuthed*` wrappers' types don't trip
// excess-property checks.
export function makePairedDeviceQueries<Device>(kind: PairedDeviceQueriesKind<Device>) {
  const { listKey, api } = kind

  /**
   * What a pairing code would pair. A POST on the wire, but a pure read in effect, so it is a
   * query keyed by the code: it runs as soon as a well-formed code is present (from `?code=` or
   * typed) and never caches past the page (`gcTime: 0` — a code is single-use and short-lived).
   */
  function usePairingPreview(code: MaybeRefOrGetter<string>, enabled: MaybeRefOrGetter<boolean>) {
    const kindEnabled = kind.useEnabled()
    const options = {
      queryKey: [kind.pairingKey, code] as const,
      queryFn: (token: string) => api.previewPairing(token, toValue(code)),
      staleTime: 0,
      gcTime: 0,
      retry: false,
      refetchOnWindowFocus: false,
      enabled: computed(() => kindEnabled.value && toValue(enabled)),
    }
    return useAuthedQuery<PairingPreview>(options)
  }

  function useApprove() {
    const qc = useQueryClient()
    const options = {
      mutationFn: (token: string, vars: ApproveDevicePairingVars) =>
        api.approvePairing(token, vars.code, vars.name),
      onSettled: () => qc.invalidateQueries({ queryKey: listKey }),
    }
    return useAuthedMutation<Device, ApproveDevicePairingVars>(options)
  }

  function useRename() {
    const qc = useQueryClient()
    const options = {
      mutationFn: (token: string, vars: RenameDeviceVars) => api.rename(token, vars.id, vars.name),
      onSettled: () => qc.invalidateQueries({ queryKey: listKey, exact: true }),
    }
    return useAuthedMutation<Device, RenameDeviceVars>(options)
  }

  function useUnpair() {
    const qc = useQueryClient()
    const options = {
      mutationFn: (token: string, id: number) => api.unpair(token, id),
      onSettled: (_d: void | undefined, _e: ApiError | null, id: number) => {
        kind.afterUnpair?.(qc, id)
        qc.invalidateQueries({ queryKey: listKey, exact: true })
      },
    }
    return useAuthedMutation<void, number>(options)
  }

  return { usePairingPreview, useApprove, useRename, useUnpair }
}
