import { describe, expect, it } from 'vitest'
import { codeChallenge, createAppSignIn, readAppCallback } from '../appSignIn'

const REDIRECT = 'app.tcglense.mobile:/auth/callback'

describe('createAppSignIn', () => {
  it('sends the challenge, never the verifier', async () => {
    const signIn = await createAppSignIn('https://cards.example', REDIRECT)
    const url = new URL(signIn.url)
    expect(url.origin + url.pathname).toBe('https://cards.example/cli-login')
    expect(Object.fromEntries(url.searchParams)).toEqual({
      redirect_uri: REDIRECT,
      state: signIn.state,
      code_challenge: await codeChallenge(signIn.codeVerifier),
    })
    expect(signIn.url).not.toContain(signIn.codeVerifier)
    expect(signIn.codeVerifier).toMatch(/^[0-9a-f]{64}$/)
    expect(signIn.state).toMatch(/^[0-9a-f]{64}$/)
    expect(signIn.state).not.toBe(signIn.codeVerifier)
  })

  it('hashes to lowercase hex, as the server does', async () => {
    // SHA-256("hello").
    expect(await codeChallenge('hello')).toBe(
      '2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824',
    )
  })
})

describe('readAppCallback', () => {
  const signIn = { state: 'st', redirectUri: REDIRECT }

  it('reads the code or the refusal', () => {
    expect(readAppCallback(`${REDIRECT}?code=abc&state=st`, signIn)).toEqual({
      kind: 'code',
      code: 'abc',
    })
    expect(readAppCallback(`${REDIRECT}?code=abc&state=st#`, signIn)).toEqual({
      kind: 'code',
      code: 'abc',
    })
    expect(readAppCallback(`${REDIRECT}?error=access_denied&state=st`, signIn)).toEqual({
      kind: 'denied',
    })
  })

  it.each([
    `${REDIRECT}?code=abc&state=other`,
    `${REDIRECT}?code=abc`,
    REDIRECT,
    `${REDIRECT}/x?code=abc&state=st`,
    `https://evil.example/?code=abc&state=st`,
    '',
  ])('ignores %j', (url) => {
    expect(readAppCallback(url, signIn)).toEqual({ kind: 'unrelated' })
  })

  it('matches nothing when no sign-in is pending', () => {
    expect(
      readAppCallback(`${REDIRECT}?code=abc&state=`, { state: '', redirectUri: REDIRECT }),
    ).toEqual({ kind: 'unrelated' })
  })
})
