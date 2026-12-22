import { shallowRef } from 'vue'
import { ApiError } from '@/lib/api'
import type { User } from '@/lib/api'
import {
  exchangeAppCode,
  logoutAppSession,
  REFRESH_REFUSED,
  refreshAppSession,
} from '@/lib/api/appSession'
import { secureValue, type SecureValue } from './secureValue'

// The app's refresh token: where it is kept and what each answer to a refresh means. The auth
// store calls these inside its session queue, which is what makes them one at a time; nothing
// else may. A refresh token never leaves this module.

export interface OpenedSession {
  access_token: string
  user: User
}

export type RefreshOutcome =
  | { kind: 'session'; session: OpenedSession }
  /** Nothing stored: signed out. */
  | { kind: 'none' }
  /** The session is over; the stored token is gone. */
  | { kind: 'ended' }
  /** No verdict (offline, timeout, server error, unknown 401): the token is kept for a later try. */
  | { kind: 'kept' }

const tokenStore = secureValue('refresh_token')

/** Why the app is unexpectedly signed out, for the shell to show. `null` = nothing to say. */
export const sessionNotice = shallowRef<string | null>(null)

const NOTICE = {
  ended: 'You have been signed out. Sign in again to continue.',
  unsaved: 'Your sign-in could not be saved on this device, so you have been signed out.',
  unsupported:
    'This server is not accepting the app’s sign-in right now. Your sign-in is still saved; try again later.',
}

/** The token is only usable once it is stored, so a failed write gets one more try. */
async function save(store: SecureValue, token: string): Promise<boolean> {
  for (let attempt = 0; attempt < 2; attempt += 1) {
    try {
      await store.write(token)
      return true
    } catch {
      // Tried again, then reported to the caller.
    }
  }
  return false
}

async function forget(store: SecureValue): Promise<void> {
  // A token that can't be removed is already dead on the server: the next refresh says so again.
  await store.clear().catch(() => undefined)
}

/** A token that couldn't be stored must not stay valid with nobody holding it. */
async function abandon(store: SecureValue, token: string): Promise<void> {
  await forget(store)
  void logoutAppSession(token).catch(() => undefined)
}

/** The code of a refused refresh. A 401 without one didn't come from the refresh endpoint (a proxy,
 * say), and like any other failure it says nothing about the token. */
function refusalCode(error: unknown): string | undefined {
  return error instanceof ApiError && error.status === 401 ? error.code : undefined
}

/** Rotate the stored token. Call only from the auth store's session queue. */
export async function refreshStoredSession(
  store: SecureValue = tokenStore,
): Promise<RefreshOutcome> {
  const ended = async (notice: string): Promise<RefreshOutcome> => {
    await forget(store)
    sessionNotice.value = notice
    return { kind: 'ended' }
  }

  const presented = new Set<string>()
  try {
    for (;;) {
      const token = await store.read()
      if (!token) return { kind: 'none' }
      // Superseded, and storage holds nothing newer: the answer that carried the successor was
      // lost. The old token must not be sent again.
      if (presented.has(token)) return await ended(NOTICE.ended)
      presented.add(token)

      try {
        const answer = await refreshAppSession(token)
        // Stored before anything uses the answer: the token just presented is already spent.
        if (!(await save(store, answer.refresh_token))) {
          await abandon(store, answer.refresh_token)
          sessionNotice.value = NOTICE.unsaved
          return { kind: 'ended' }
        }
        sessionNotice.value = null
        return {
          kind: 'session',
          session: { access_token: answer.access_token, user: answer.user },
        }
      } catch (error) {
        switch (refusalCode(error)) {
          case REFRESH_REFUSED.superseded:
            continue
          case REFRESH_REFUSED.invalid:
            return await ended(NOTICE.ended)
          case REFRESH_REFUSED.missing:
            // The server ignored the body: app sign-in is off there. Not a dead session.
            sessionNotice.value = NOTICE.unsupported
            return { kind: 'kept' }
          default:
            // No code, or one this version doesn't know: never clear a token on that.
            return { kind: 'kept' }
        }
      }
    }
  } catch {
    // Secure storage couldn't be read.
    return { kind: 'kept' }
  }
}

/** Spend a sign-in code and store the session it opens. Rejects if either half fails. */
export async function openStoredSession(
  args: Parameters<typeof exchangeAppCode>[0],
  store: SecureValue = tokenStore,
): Promise<OpenedSession> {
  const answer = await exchangeAppCode(args)
  if (!(await save(store, answer.refresh_token))) {
    await abandon(store, answer.refresh_token)
    throw new Error('This device could not save your sign-in. Please try again.')
  }
  sessionNotice.value = null
  return { access_token: answer.access_token, user: answer.user }
}

/** Whether a session may still be stored. One that can't be read counts: it is kept, not gone. */
export async function hasStoredSession(store: SecureValue = tokenStore): Promise<boolean> {
  return store.read().then(Boolean, () => true)
}

/** Sign out: forget the token first, so it is gone from the device even offline, then revoke it. */
export async function endStoredSession(store: SecureValue = tokenStore): Promise<void> {
  const token = await store.read().catch(() => null)
  await forget(store)
  sessionNotice.value = null
  if (token) await logoutAppSession(token)
}
