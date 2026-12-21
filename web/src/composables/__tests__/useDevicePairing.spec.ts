import { beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope, nextTick, ref, type Ref } from 'vue'
import { ApiError } from '@/lib/api'
import { PAIRING_CODE_NOT_FOUND } from '@/lib/printers'
import { LIFE_DEVICE_PAIRING_CODE_NOT_FOUND } from '@/lib/devicePairing'

// The shared pairing engine behind `/printers/pair` and `/life-devices/pair`: code
// normalisation, URL mirroring, the approve flow and — per device kind — the 404 wording.

const router = vi.hoisted(() => ({
  route: { query: {} as Record<string, unknown> },
  replace: vi.fn<(to: unknown) => Promise<void>>(),
}))
vi.mock('vue-router', () => ({
  useRoute: () => router.route,
  useRouter: () => ({ replace: router.replace }),
}))

const { useDevicePairing } = await import('@/composables/useDevicePairing')

interface FakeDevice {
  id: number
  name: string
}

function fakeKind(notFoundMessage: string) {
  const previewError = ref<unknown>(null)
  const previewData = ref<unknown>(null)
  const previewed: string[] = []
  const mutateAsync = vi.fn<(vars: { code: string; name: string }) => Promise<FakeDevice>>()
  const kind = {
    defaultName: 'Device',
    notFoundMessage,
    usePreview: (code: Ref<string>, enabled: () => boolean) => {
      if (enabled()) previewed.push(code.value)
      return { error: previewError, data: previewData } as never
    },
    useApprove: () => ({ mutateAsync, isPending: ref(false) }) as never,
  }
  return { kind, previewError, previewData, previewed, mutateAsync }
}

function run<T>(body: () => T): T {
  return effectScope().run(body) as T
}

beforeEach(() => {
  router.route = { query: {} }
  router.replace.mockReset().mockResolvedValue()
})

describe('useDevicePairing', () => {
  it('takes a well-formed code from the URL, normalised', () => {
    router.route = { query: { code: 'abcd efgh' } }
    const { kind, previewed } = fakeKind(PAIRING_CODE_NOT_FOUND)
    const pairing = run(() => useDevicePairing(kind))
    expect(pairing.input.value).toBe('ABCD-EFGH')
    expect(pairing.code.value).toBe('ABCD-EFGH')
    expect(previewed).toEqual(['ABCD-EFGH'])
  })

  it('ignores a malformed URL code', () => {
    router.route = { query: { code: 'nope' } }
    const { kind, previewed } = fakeKind(PAIRING_CODE_NOT_FOUND)
    const pairing = run(() => useDevicePairing(kind))
    expect(pairing.code.value).toBe('')
    expect(previewed).toEqual([])
  })

  it('normalises a typed code on submit and mirrors it into the URL', async () => {
    const { kind } = fakeKind(PAIRING_CODE_NOT_FOUND)
    const pairing = run(() => useDevicePairing(kind))
    pairing.input.value = 'wxyz-2345'
    expect(pairing.inputShaped.value).toBe(true)
    pairing.submitCode()
    expect(pairing.code.value).toBe('WXYZ-2345')
    await nextTick()
    expect(router.replace).toHaveBeenCalledWith({ query: { code: 'WXYZ-2345' } })
  })

  it('words a 404 per device kind', () => {
    for (const notFound of [PAIRING_CODE_NOT_FOUND, LIFE_DEVICE_PAIRING_CODE_NOT_FOUND]) {
      const { kind, previewError } = fakeKind(notFound)
      const pairing = run(() => useDevicePairing(kind))
      previewError.value = new ApiError('not found', 404)
      expect(pairing.previewError.value).toBe(notFound)
    }
    expect(LIFE_DEVICE_PAIRING_CODE_NOT_FOUND).not.toMatch(/print/i)
  })

  it('approves under the trimmed name, and words a failed approval', async () => {
    router.route = { query: { code: 'ABCD-EFGH' } }
    const { kind, previewData, mutateAsync } = fakeKind(LIFE_DEVICE_PAIRING_CODE_NOT_FOUND)
    const pairing = run(() => useDevicePairing(kind))
    previewData.value = { model: null }
    pairing.name.value = '  Kitchen  '
    mutateAsync.mockRejectedValueOnce(new ApiError('gone', 404))
    await pairing.confirm()
    expect(pairing.approveError.value).toBe(LIFE_DEVICE_PAIRING_CODE_NOT_FOUND)
    mutateAsync.mockResolvedValueOnce({ id: 3, name: 'Kitchen' })
    await pairing.confirm()
    expect(mutateAsync).toHaveBeenLastCalledWith({ code: 'ABCD-EFGH', name: 'Kitchen' })
    expect(pairing.paired.value).toEqual({ id: 3, name: 'Kitchen' })
    expect(pairing.approveError.value).toBeNull()
  })
})
