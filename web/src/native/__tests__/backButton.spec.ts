import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { Router } from 'vue-router'

const app = vi.hoisted(() => ({
  press: () => {},
  minimizeApp: vi.fn<() => Promise<void>>(),
}))
vi.mock('@capacitor/app', () => ({
  App: {
    minimizeApp: app.minimizeApp,
    addListener: async (_event: string, listener: () => void) => {
      app.press = listener
    },
  },
}))

import { decideBack, installBackButton } from '../backButton'

it('decides', () => {
  const at = (path: string, hasHistory: boolean, overlayOpen = false, overlayInUrl = false) =>
    decideBack({ path, hasHistory, overlayOpen, overlayInUrl })
  expect(at('/decks', true, true)).toBe('close-overlay')
  expect(at('/decks', true)).toBe('back')
  expect(at('/cards', true, true, true)).toBe('back')
  expect(at('/cards', false, true, true)).toBe('close-overlay')
  expect(at('/', true)).toBe('back')
  expect(at('/decks', false)).toBe('home')
  expect(at('/', false)).toBe('minimize')
})

const router = { back: vi.fn<() => void>(), currentRoute: { value: { path: '/', query: {} } } }

beforeEach(() => {
  router.back.mockReset()
  app.minimizeApp.mockReset().mockResolvedValue(undefined)
  history.replaceState({ back: '/cards' }, '')
  installBackButton(router as unknown as Router)
})
afterEach(() => {
  document.body.innerHTML = ''
})

/** A press, and the moment the handler gives an overlay to close. */
async function press() {
  app.press()
  await new Promise((resolve) => setTimeout(resolve, 5))
}

function dialog(html = '') {
  document.body.innerHTML = `<div role="dialog" data-state="open">${html}</div>`
  return document.querySelector<HTMLElement>('[role="dialog"]')!
}

/** What reka does: close on an Escape that nothing inside took. */
function closesOnEscape(overlay: HTMLElement, when = () => true) {
  const listener = (event: KeyboardEvent) => {
    if (event.key === 'Escape' && !event.defaultPrevented && when()) {
      overlay.dataset.state = 'closed'
    }
  }
  window.addEventListener('keydown', listener)
  return () => window.removeEventListener('keydown', listener)
}

it('closes an open dialog with Escape, then goes back', async () => {
  const stop = closesOnEscape(dialog())
  await press()
  expect(router.back).not.toHaveBeenCalled()
  await press()
  expect(router.back).toHaveBeenCalledTimes(1)
  stop()
})

it('is not trapped by a dialog that keeps ignoring Escape', async () => {
  dialog()
  await press()
  expect(router.back).not.toHaveBeenCalled()
  await press()
  expect(router.back).toHaveBeenCalledTimes(1)
})

it('closes a dialog that was only busy the first time', async () => {
  const overlay = dialog()
  let busy = true
  const stop = closesOnEscape(overlay, () => !busy)
  await press()
  busy = false
  await press()
  expect(overlay.dataset.state).toBe('closed')
  expect(router.back).not.toHaveBeenCalled()
  stop()
})

it('does not count an Escape taken by something inside the overlay', async () => {
  const overlay = dialog('<input />')
  const stop = closesOnEscape(overlay)
  const input = overlay.querySelector('input')!
  input.focus()
  // A suggestion list, reopened by typing between the presses.
  let listOpen = true
  input.addEventListener('keydown', (event) => {
    if (listOpen) event.preventDefault()
    listOpen = false
  })
  await press()
  listOpen = true
  await press()
  expect(router.back).not.toHaveBeenCalled()
  await press()
  expect(overlay.dataset.state).toBe('closed')
  expect(router.back).not.toHaveBeenCalled()
  stop()
})

it('closes the play table’s pinned card, even from the chat box, and ignores a hover one', async () => {
  document.body.innerHTML =
    '<input /><div role="dialog" data-play-preview="pinned"></div>' +
    '<div role="dialog" data-state="open"></div>'
  document.querySelector('input')!.focus()
  const preview = document.querySelector<HTMLElement>('[data-play-preview]')!
  const targets: EventTarget[] = []
  const onKeydown = (event: KeyboardEvent) => {
    targets.push(event.target!)
    preview.remove()
  }
  window.addEventListener('keydown', onKeydown, { once: true })
  await press()
  expect(targets).toEqual([preview])
  expect(router.back).not.toHaveBeenCalled()

  document.body.innerHTML = '<div role="dialog" data-play-preview=""></div>'
  await press()
  expect(router.back).toHaveBeenCalledTimes(1)
})

it('leaves the app at the start of the history', () => {
  history.replaceState({ back: null }, '')
  app.press()
  expect(app.minimizeApp).toHaveBeenCalled()
})
