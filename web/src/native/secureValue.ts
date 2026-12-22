import { Capacitor } from '@capacitor/core'
import {
  KeychainAccess,
  SecureStorage,
  StorageError,
  StorageErrorType,
} from '@aparajita/capacitor-secure-storage'

// One string in the platform's secure storage: the iOS Keychain, or on Android a file encrypted
// with a key the Keystore holds. The only place the app may keep a credential — never
// `@capacitor/preferences`, `localStorage` or IndexedDB, which are plain files.

export interface SecureValue {
  /** `null` when nothing is stored. Rejects when the store itself can't be read. */
  read(): Promise<string | null>
  write(value: string): Promise<void>
  clear(): Promise<void>
}

// Readable while the screen is locked (a refresh in flight as the phone locks must still be able
// to save its answer), and never moved to another device by a backup.
let configured: Promise<void> | null = null
function configure(): Promise<void> {
  configured ??= SecureStorage.setDefaultKeychainAccess(
    KeychainAccess.afterFirstUnlockThisDeviceOnly,
  )
  return configured
}

/**
 * Rejects when the iOS Keychain isn't working. The plugin answers a failed Keychain read with the
 * same `null` as a missing item, but it does report a failed write; the value read back shows
 * that reading works too. Android reports both, so it needs no check.
 */
async function checkKeychain(): Promise<void> {
  await configure()
  await SecureStorage.setItem('probe', 'ok')
  if ((await SecureStorage.getItem('probe')) !== 'ok') throw new Error('The Keychain is unreadable')
}

export function secureValue(key: string): SecureValue {
  return {
    async read() {
      try {
        const value = await SecureStorage.getItem(key)
        if (value || Capacitor.getPlatform() !== 'ios') return value || null
        await checkKeychain()
        // Working now, so this answer counts, even if the first one was a failure.
        return (await SecureStorage.getItem(key)) || null
      } catch (error) {
        // Stored but undecryptable: it will never be readable, so it counts as absent.
        if (error instanceof StorageError && error.code === StorageErrorType.invalidData) {
          return null
        }
        throw error
      }
    },
    async write(value) {
      await configure()
      await SecureStorage.setItem(key, value)
    },
    clear: () => SecureStorage.removeItem(key),
  }
}
