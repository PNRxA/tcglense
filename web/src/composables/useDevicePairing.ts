import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import type { UseMutationReturnType, UseQueryReturnType } from '@tanstack/vue-query'
import type { Ref } from 'vue'
import { isPairingCodeShaped, normalizePairingCode, type ApiError } from '@/lib/api'
import type { PairingPreview } from '@/lib/api/generated'
import { devicePairingErrorMessage } from '@/lib/devicePairing'

/** The API's device-name limit (every kind). */
export const MAX_DEVICE_NAME = 40

/** What a device kind plugs into the shared pairing engine. */
export interface DevicePairingKind<Device> {
  /** The name offered for a new device. */
  defaultName: string
  /** The 404 (unknown / expired / used code) wording: where this kind's fresh code comes from. */
  notFoundMessage: string
  /** Its preview query, keyed by the code being checked. */
  usePreview: (
    code: Ref<string>,
    enabled: () => boolean,
  ) => UseQueryReturnType<PairingPreview, ApiError>
  /** Its approve mutation. */
  useApprove: () => UseMutationReturnType<Device, ApiError, { code: string; name: string }, unknown>
}

// The engine of a `/<kind>/pair` page: the code comes from `?code=` (the device's QR) or is
// typed; either way it is normalised (case, dashes, spaces), previewed as soon as it is
// well-formed, and approved under a name. The code is mirrored back into the URL so a reload
// keeps it. Shared by every paired-device kind (printers, life counters, card displays).
export function useDevicePairing<Device>(kind: DevicePairingKind<Device>) {
  const route = useRoute()
  const router = useRouter()

  const fromQuery = typeof route.query.code === 'string' ? route.query.code : ''
  const input = ref(normalizePairingCode(fromQuery))
  /** The code being previewed — set on submit (or straight from the URL). */
  const code = ref(isPairingCodeShaped(input.value) ? input.value : '')
  const name = ref(kind.defaultName)
  const paired = ref<Device | null>(null) as Ref<Device | null>
  const approveError = ref<string | null>(null)

  const inputShaped = computed(() => isPairingCodeShaped(normalizePairingCode(input.value)))

  const preview = kind.usePreview(code, () => code.value !== '' && paired.value === null)
  const approve = kind.useApprove()

  const previewError = computed(() =>
    preview.error.value
      ? devicePairingErrorMessage(preview.error.value, kind.notFoundMessage)
      : null,
  )

  watch(code, (value) => {
    approveError.value = null
    if ((route.query.code ?? '') !== value) {
      void router.replace({ query: { ...route.query, code: value || undefined } })
    }
  })

  /** Use the typed code (the manual-entry form's submit). */
  function submitCode() {
    const normalised = normalizePairingCode(input.value)
    input.value = normalised
    if (isPairingCodeShaped(normalised)) code.value = normalised
  }

  /** Start over with a different code. */
  function clearCode() {
    code.value = ''
    input.value = ''
  }

  const trimmedName = computed(() => name.value.trim())
  const canApprove = computed(
    () =>
      Boolean(preview.data.value) &&
      trimmedName.value.length > 0 &&
      trimmedName.value.length <= MAX_DEVICE_NAME &&
      !approve.isPending.value,
  )

  async function confirm() {
    if (!canApprove.value) return
    approveError.value = null
    try {
      paired.value = await approve.mutateAsync({ code: code.value, name: trimmedName.value })
    } catch (err) {
      approveError.value = devicePairingErrorMessage(err, kind.notFoundMessage)
    }
  }

  return {
    input,
    inputShaped,
    code,
    name,
    preview,
    previewError,
    approving: approve.isPending,
    approveError,
    canApprove,
    paired,
    submitCode,
    clearCode,
    confirm,
  }
}

export type DevicePairing<Device> = ReturnType<typeof useDevicePairing<Device>>
