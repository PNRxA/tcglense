import { beforeEach, describe, expect, it, vi } from 'vitest'

const plugin = vi.hoisted(() => ({
  setDefaultKeychainAccess: vi.fn<(access: number) => Promise<void>>(async () => undefined),
  getItem: vi.fn<(key: string) => Promise<string | null | undefined>>(),
  setItem: vi.fn<(key: string, value: string) => Promise<void>>(async () => undefined),
  removeItem: vi.fn<(key: string) => Promise<void>>(async () => undefined),
}))
const platform = vi.hoisted(() => ({ name: 'android' }))
vi.mock('@capacitor/core', async (importOriginal) => {
  const core = await importOriginal<typeof import('@capacitor/core')>()
  return { ...core, Capacitor: { ...core.Capacitor, getPlatform: () => platform.name } }
})
vi.mock('@aparajita/capacitor-secure-storage', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@aparajita/capacitor-secure-storage')>()),
  SecureStorage: plugin,
}))

import { KeychainAccess, StorageError, StorageErrorType } from '@aparajita/capacitor-secure-storage'
import { secureValue } from '../secureValue'

beforeEach(() => {
  vi.clearAllMocks()
  plugin.getItem.mockReset()
  platform.name = 'android'
})

it('writes only once the keychain is set to this device, readable while locked', async () => {
  await secureValue('k').write('token')
  expect(plugin.setDefaultKeychainAccess).toHaveBeenCalledWith(
    KeychainAccess.afterFirstUnlockThisDeviceOnly,
  )
  expect(plugin.setItem).toHaveBeenCalledWith('k', 'token')
})

it('reads a missing value as null, however the platform spells it', async () => {
  for (const missing of [null, undefined, '']) {
    plugin.getItem.mockResolvedValueOnce(missing)
    expect(await secureValue('k').read()).toBeNull()
  }
})

it('reads corrupt data as absent, and reports a store it cannot read', async () => {
  plugin.getItem.mockRejectedValueOnce(new StorageError('bad', StorageErrorType.invalidData))
  expect(await secureValue('k').read()).toBeNull()
  plugin.getItem.mockRejectedValueOnce(new StorageError('os', StorageErrorType.osError))
  await expect(secureValue('k').read()).rejects.toThrow('os')
})

// The iOS plugin answers a failed read with null, like a missing item.
describe('a null from the iOS Keychain', () => {
  beforeEach(() => {
    platform.name = 'ios'
  })

  it('is "nothing stored" when the Keychain works', async () => {
    plugin.getItem.mockImplementation(async (key) => (key === 'probe' ? 'ok' : null))
    expect(await secureValue('k').read()).toBeNull()
  })

  it('is an error when the Keychain cannot be written or read', async () => {
    plugin.getItem.mockResolvedValue(null)
    await expect(secureValue('k').read()).rejects.toThrow('unreadable')
    plugin.setItem.mockRejectedValueOnce(new StorageError('os', StorageErrorType.osError))
    await expect(secureValue('k').read()).rejects.toThrow('os')
  })

  it('is asked again once the Keychain is known to work', async () => {
    plugin.getItem
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce('ok')
      .mockResolvedValueOnce('token')
    expect(await secureValue('k').read()).toBe('token')
  })
})
