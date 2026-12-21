/*
 * The binder form's page-layout steppers stay put: the page miniature beside them is drawn in
 * a fixed box and the "cards per page" count has its own line, so stepping rows/columns from
 * the minimum to the maximum (and back) never moves a stepper button or resizes the dialog.
 * And the "add cards" picker — near full-screen on a phone or a folded foldable, so there's
 * almost no overlay to tap — keeps a visible Close button inside the viewport.
 * And "Fill N gaps": a linked binder that imported a set with gaps, once the collection holds
 * more of the set, fills the gaps from the collection in one confirmed action.
 *
 * The front cover: a binder created with two cover pockets opens on its cover; a card placed in
 * a cover pocket shows there and in the shelf tile's display window; shrinking the cover below
 * the filled pocket is refused with the server's message.
 *
 * Needs the API running with the offline dummy catalog (SEED_DUMMY_DATA) for the seeded
 * account — see security.spec.ts for why readiness, not liveness, is the gate. Without an
 * API (or without the seeded account) the spec skips rather than fails.
 */
/* eslint-disable playwright/no-skipped-test */
import { test, expect, type APIRequestContext, type Locator, type Page } from '@playwright/test'

// The verified account seeded by SEED_DUMMY_DATA (api/src/tasks.rs).
const SEEDED_EMAIL = 'e2e@tcglense.test'
const SEEDED_PASSWORD = 'password123'
// A search the dummy catalog answers with a full page of results (the picker shows 24), so
// the result list overflows and the panel sits at its height cap.
const MANY_HITS = 'dummy'
const MIN_HITS = 20

async function apiReachable(request: APIRequestContext): Promise<boolean> {
  try {
    const res = await request.get('/api/ready')
    return res.ok()
  } catch {
    return false
  }
}

async function seededAccountExists(request: APIRequestContext): Promise<boolean> {
  const res = await request.post('/api/auth/login', {
    data: { email: SEEDED_EMAIL, password: SEEDED_PASSWORD },
  })
  return res.ok()
}

async function loginViaUi(page: Page) {
  await page.goto('/login')
  await page.locator('#email').fill(SEEDED_EMAIL)
  await page.locator('#password').fill(SEEDED_PASSWORD)
  await page.getByRole('button', { name: /sign in/i }).click()
  // Signing in straight from /login (no ?redirect=) lands on the homepage.
  await expect(page).toHaveURL(/\/$/)
}

async function apiToken(request: APIRequestContext): Promise<string> {
  const res = await request.post('/api/auth/login', {
    data: { email: SEEDED_EMAIL, password: SEEDED_PASSWORD },
  })
  expect(res.ok()).toBe(true)
  return (await res.json()).access_token as string
}

/** A short tag for the focused element, so a focus assertion says what did get focus. */
function focusedElement(page: Page): Promise<string> {
  return page.evaluate(() => {
    const el = document.activeElement
    if (!el) return 'nothing'
    const role = el.getAttribute('role')
    const label = el.getAttribute('aria-label')
    return `${el.tagName.toLowerCase()}${role ? `[role=${role}]` : ''}${label ? `[${label}]` : ''}`
  })
}

async function boxOf(locator: Locator) {
  const box = await locator.boundingBox()
  expect(box).not.toBeNull()
  return box!
}

test.describe('binder form', () => {
  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), 'API not reachable; skipping')
    test.skip(
      !(await seededAccountExists(request)),
      'seeded e2e account unavailable (API not running with SEED_DUMMY_DATA)',
    )
  })

  test('the page-layout steppers never move as rows and columns change', async ({ page }) => {
    await loginViaUi(page)
    await page.goto('/binders/mtg')
    // An empty shelf offers the button twice (header + empty state); either opens the form.
    await page
      .getByRole('button', { name: /new binder/i })
      .first()
      .click()

    const dialog = page.getByRole('dialog')
    await expect(dialog.getByRole('heading', { name: 'New binder' })).toBeVisible()

    const steppers = {
      fewerRows: dialog.getByRole('button', { name: 'Fewer rows' }),
      moreRows: dialog.getByRole('button', { name: 'More rows' }),
      fewerCols: dialog.getByRole('button', { name: 'Fewer columns' }),
      moreCols: dialog.getByRole('button', { name: 'More columns' }),
    }
    const count = dialog.getByText(/cards per page/)

    // Let the dialog's open animation settle before measuring.
    await dialog.evaluate((el) =>
      Promise.all(
        el.getAnimations({ subtree: true }).map((a: { finished: Promise<unknown> }) => a.finished),
      ),
    )

    async function snapshot() {
      return {
        dialog: await boxOf(dialog),
        fewerRows: await boxOf(steppers.fewerRows),
        moreRows: await boxOf(steppers.moreRows),
        fewerCols: await boxOf(steppers.fewerCols),
        moreCols: await boxOf(steppers.moreCols),
      }
    }
    const before = await snapshot()

    async function stepUntilDisabled(button: Locator) {
      while (await button.isEnabled()) {
        await button.click()
        expect(await snapshot()).toEqual(before)
      }
    }

    // Down to 1 × 1, up to 6 × 6 (passing 1 × 6 and 6 × 6), down again (passing 6 × 1).
    await stepUntilDisabled(steppers.fewerRows)
    await stepUntilDisabled(steppers.fewerCols)
    await expect(count).toHaveText('1 cards per page')
    await stepUntilDisabled(steppers.moreCols)
    await stepUntilDisabled(steppers.moreRows)
    await expect(count).toHaveText('36 cards per page')
    await stepUntilDisabled(steppers.fewerCols)
    await stepUntilDisabled(steppers.fewerRows)
    await expect(count).toHaveText('1 cards per page')
  })
})

test.describe('binder cover', () => {
  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), 'API not reachable; skipping')
    test.skip(
      !(await seededAccountExists(request)),
      'seeded e2e account unavailable (API not running with SEED_DUMMY_DATA)',
    )
  })

  test('a card on the cover shows on the cover and the shelf; shrinking is refused', async ({
    page,
  }) => {
    const name = `Cover e2e ${Date.now()}`
    await loginViaUi(page)
    await page.goto('/binders/mtg')
    await page
      .getByRole('button', { name: /new binder/i })
      .first()
      .click()
    const dialog = page.getByRole('dialog')
    await dialog.locator('#binder-name').fill(name)
    await dialog.getByRole('button', { name: 'More cover pockets' }).click()
    await dialog.getByRole('button', { name: 'More cover pockets' }).click()
    await expect(dialog.getByTestId('cover-slots-value')).toHaveText('2')
    await dialog.getByRole('radio', { name: /standalone/i }).click()
    await dialog.getByRole('button', { name: 'Create binder' }).click()

    // A binder with a cover opens on it.
    await expect(page).toHaveURL(/\/binders\/mtg\/\d+$/)
    const cover = page.getByTestId('binder-cover-page')
    await expect(cover).toBeVisible()
    await expect(cover.getByRole('heading', { name })).toBeVisible()
    await expect(page.getByText('Cover', { exact: true })).toBeVisible()

    // Aim the picker at cover pocket 1 and place a card there.
    await cover.getByRole('button', { name: 'Add a card to Cover pocket 1' }).click()
    const picker = page.getByRole('dialog')
    await expect(picker.getByText('Next card goes on the cover, pocket 1.')).toBeVisible()
    await picker.getByRole('textbox', { name: 'Search cards' }).fill('Dummy Black Golem')
    await picker
      .getByRole('button', { name: /^Add Dummy Black Golem/ })
      .first()
      .click()
    await expect(picker.getByText(/Added Dummy Black Golem to cover pocket 1\./)).toBeVisible()
    await expect(picker.getByText('Next card goes on the cover, pocket 2.')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(
      cover.getByRole('button', { name: /Dummy Black Golem — Cover pocket 1, actions/ }),
    ).toBeVisible()

    // Turning on reaches page 1 (an explicit ?page=1), and back to the cover.
    await page.getByRole('button', { name: 'Next page' }).click()
    await expect(page).toHaveURL(/\?page=1$/)
    await expect(cover).toBeHidden()
    await page.getByRole('button', { name: 'Previous page' }).click()
    await expect(cover).toBeVisible()

    // Shrinking the cover below the filled pocket is refused, the server's words shown.
    await page.getByRole('button', { name: 'Edit' }).click()
    const edit = page.getByRole('dialog')
    await edit.getByRole('button', { name: 'Fewer cover pockets' }).click()
    await edit.getByRole('button', { name: 'Fewer cover pockets' }).click()
    await edit.getByRole('button', { name: 'Save' }).click()
    await expect(edit.getByText(/cover pocket 1 .* still holds a card/)).toBeVisible()
    await page.keyboard.press('Escape')

    // The shelf tile shows the cover's display window, the card in its pocket.
    await page.goto('/binders/mtg')
    const tile = page.getByRole('link', { name: new RegExp(`^${name}`) })
    const window = tile.getByTestId('binder-cover-window')
    await expect(window).toBeVisible()
    await expect(window.locator('[data-cover-pocket]')).toHaveCount(2)
    // Pocket 1 holds the card; pocket 2 is drawn as an empty window.
    await expect(window.locator('[data-cover-pocket="1"] .border-dashed')).toHaveCount(0)
    await expect(window.locator('[data-cover-pocket="2"] .border-dashed')).toHaveCount(1)

    // Tidy up: delete the binder.
    await tile.click()
    await page.getByRole('button', { name: 'Delete binder' }).click()
    await page.getByRole('dialog').getByRole('button', { name: 'Delete binder' }).click()
    await expect(page).toHaveURL(/\/binders\/mtg$/)
  })
})

test.describe('binder card picker', () => {
  let token = ''
  let binderId = 0

  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), 'API not reachable; skipping')
    test.skip(
      !(await seededAccountExists(request)),
      'seeded e2e account unavailable (API not running with SEED_DUMMY_DATA)',
    )
    token = await apiToken(request)
    const res = await request.post('/api/binders/mtg', {
      headers: { Authorization: `Bearer ${token}` },
      // Linked: its picker carries the most controls (search source, and the collection
      // warning once switched to every card) — the hardest case to fit on a small screen.
      data: { name: `Picker ${Date.now()}`, linked: true },
    })
    expect(res.ok()).toBe(true)
    binderId = ((await res.json()) as { id: number }).id
  })

  test.afterEach(async ({ request }) => {
    if (!binderId) return
    await request.delete(`/api/binders/mtg/${binderId}`, {
      headers: { Authorization: `Bearer ${token}` },
    })
    binderId = 0
  })

  /** Sign in, open the binder's "add cards" picker and wait for it to settle. */
  async function openPicker(page: Page) {
    await loginViaUi(page)
    await page.goto(`/binders/mtg/${binderId}`)
    await page.getByRole('button', { name: 'Add cards' }).first().click()
    const dialog = page.getByRole('dialog')
    await expect(dialog.getByRole('heading', { name: /Add cards to/ })).toBeVisible()
    await dialog.evaluate((el) =>
      Promise.all(
        el.getAnimations({ subtree: true }).map((a: { finished: Promise<unknown> }) => a.finished),
      ),
    )
    return dialog
  }

  // Every corner of the panel stays on screen at a phone, a foldable folded and unfolded, and
  // short viewports standing in for the on-screen keyboard or landscape — with the result list
  // full, so the panel is at its height cap — and the last result can still be reached.
  for (const { width, height } of [
    { width: 344, height: 882 },
    { width: 690, height: 829 },
    { width: 690, height: 420 },
    { width: 344, height: 480 },
  ]) {
    test(`the panel fits a ${width}×${height} screen`, async ({ page }) => {
      await page.setViewportSize({ width, height })
      const dialog = await openPicker(page)
      await dialog.getByRole('button', { name: 'All cards' }).click()
      await dialog.getByRole('textbox', { name: 'Search cards' }).fill(MANY_HITS)
      const results = dialog.getByRole('button', { name: /^Add / })
      await expect(results.nth(MIN_HITS - 1)).toBeAttached()

      const inViewport = async (locator: Locator, what: string) => {
        const box = await boxOf(locator)
        expect(box.y, `${what}: top`).toBeGreaterThanOrEqual(0)
        expect(box.y + box.height, `${what}: bottom`).toBeLessThanOrEqual(height + 0.5)
        expect(box.x, `${what}: left`).toBeGreaterThanOrEqual(0)
        expect(box.x + box.width, `${what}: right`).toBeLessThanOrEqual(width + 0.5)
      }
      await inViewport(dialog, 'panel')
      await inViewport(dialog.getByRole('button', { name: 'Close' }), 'Close button')
      await inViewport(dialog.getByRole('textbox', { name: 'Search cards' }), 'search box')

      // Scroll everything that scrolls (the result list, and the panel on a short screen) to
      // its end: the last result's bottom edge comes on screen. (A tile can be taller than the
      // list's minimum height, so "fully on screen at once" isn't the bar — reachable is.)
      const last = results.last()
      await last.evaluate((el) => {
        for (let node = el.parentElement; node; node = node.parentElement) {
          if (node.scrollHeight > node.clientHeight) node.scrollTop = node.scrollHeight
        }
      })
      const end = await boxOf(last)
      expect(end.y + end.height, 'last result: bottom').toBeLessThanOrEqual(height + 0.5)
      expect(end.y + end.height, 'last result: bottom').toBeGreaterThan(0)
      // Scrolled to the end, the panel and its Close button are still on screen.
      await inViewport(dialog, 'panel after scrolling')
      await inViewport(dialog.getByRole('button', { name: 'Close' }), 'Close after scrolling')
    })
  }

  test('with a mouse, opening focuses the search box', async ({ page }) => {
    const dialog = await openPicker(page)
    await expect(dialog.getByRole('textbox', { name: 'Search cards' })).toBeFocused()
  })

  test.describe('on a folded foldable', () => {
    // The cover screen of a foldable, as a touch device (isMobile makes `pointer: coarse`
    // true in Chromium; Firefox has no mobile emulation). The picker covers nearly all of it.
    test.skip(({ browserName }) => browserName === 'firefox', 'no isMobile in Firefox')
    test.use({ viewport: { width: 344, height: 882 }, isMobile: true, hasTouch: true })

    test('the Close button is on screen and closes the picker', async ({ page }) => {
      const dialog = await openPicker(page)
      expect(await page.evaluate(() => matchMedia('(pointer: coarse)').matches)).toBe(true)

      const close = dialog.getByRole('button', { name: 'Close' })
      await expect(close).toBeVisible()
      // Wholly on screen — not clipped by a panel taller than the visible viewport.
      const box = await boxOf(close)
      const viewport = page.viewportSize()!
      expect(box.x).toBeGreaterThanOrEqual(0)
      expect(box.y).toBeGreaterThanOrEqual(0)
      expect(box.x + box.width).toBeLessThanOrEqual(viewport.width)
      expect(box.y + box.height).toBeLessThanOrEqual(viewport.height)

      // Opening focuses the panel itself: not the X, and not the search box (which would
      // raise the on-screen keyboard over half the dialog).
      await expect
        .poll(() => focusedElement(page), {
          message: 'the focused element after opening on a touch screen',
        })
        .toBe('div[role=dialog]')
      await expect(close).not.toBeFocused()
      await expect(dialog.getByRole('textbox', { name: 'Search cards' })).not.toBeFocused()

      await close.tap()
      await expect(dialog).toBeHidden()
    })
  })
})

/*
 * A gap reserved by hand: the picker's "Leave a gap" mode reserves the target pocket for the
 * clicked card — a dimmed ghost in the grid, not a copy — and "Clear gap" ends it. A set
 * import's gaps are filled from cards added to the collection afterwards ("Fill N gaps").
 */
test.describe('binder gaps', () => {
  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), 'API not reachable; skipping')
    test.skip(
      !(await seededAccountExists(request)),
      'seeded e2e account unavailable (API not running with SEED_DUMMY_DATA)',
    )
  })

  test('a gap is reserved through the picker, shown as a ghost and cleared', async ({
    page,
    request,
  }) => {
    const login = await request.post('/api/auth/login', {
      data: { email: SEEDED_EMAIL, password: SEEDED_PASSWORD },
    })
    const token = (await login.json()).access_token as string
    const headers = { authorization: `Bearer ${token}` }
    const created = await request.post('/api/binders/mtg', {
      headers,
      data: { name: `Gaps ${Date.now()}`, linked: true },
    })
    expect(created.ok()).toBe(true)
    const binderId = (await created.json()).id as number

    try {
      await loginViaUi(page)
      await page.goto(`/binders/mtg/${binderId}`)
      await page.getByRole('button', { name: 'Leave gaps' }).click()

      const dialog = page.getByRole('dialog')
      await expect(dialog.getByText('Next gap goes in slot 1 (page 1).')).toBeVisible()
      // A gap has no finish, and a linked binder searches every card in this mode.
      await expect(dialog.getByRole('group', { name: 'Finish' })).toHaveCount(0)
      await dialog.getByLabel('Search cards').fill('Drake')
      const result = dialog.getByRole('button', { name: /^Reserve a gap for .*Drake/ }).first()
      await result.click()
      await expect(dialog.getByText(/^Reserved slot 1 for .*Drake\.$/)).toBeVisible()
      await expect(dialog.getByText('Next gap goes in slot 2 (page 1).')).toBeVisible()
      await page.keyboard.press('Escape')

      const ghost = page.locator('[data-slot-position="0"] [data-reserved]')
      await expect(ghost).toBeVisible()
      await ghost.click()
      await page.getByRole('menuitem', { name: 'Clear gap' }).click()
      await expect(page.locator('[data-reserved]')).toHaveCount(0)
      await expect(page.getByRole('button', { name: 'Add a card to Slot 1' })).toBeVisible()
    } finally {
      await request.delete(`/api/binders/mtg/${binderId}`, { headers })
    }
  })

  test('fills the gaps a set import left from cards added to the collection', async ({
    page,
    request,
  }) => {
    const token = await apiToken(request)
    const headers = { Authorization: `Bearer ${token}` }
    // A linked binder holding the dummy set `dmu` with a gap for every printing not owned.
    const created = await request.post('/api/binders/mtg', {
      headers,
      data: {
        name: `Gaps ${Date.now()}`,
        linked: true,
        import: { source: { kind: 'set', code: 'dmu' }, leave_gaps: true },
      },
    })
    expect(created.ok()).toBe(true)
    const binder = await created.json()
    const added: string[] = []
    try {
      // Two of its gaps' cards arrive in the collection.
      const gaps = (
        binder.reserved as { card: { id: string }; fill_copy: { card_id: string } | null }[]
      ).filter((r) => !r.fill_copy)
      test.skip(gaps.length < 2, 'the seeded collection already holds the dummy set')
      for (const gap of gaps.slice(0, 2)) {
        const res = await request.post(`/api/collection/mtg/cards/${gap.card.id}/adjust`, {
          headers,
          data: { quantity_delta: 1 },
        })
        expect(res.ok()).toBe(true)
        added.push(gap.card.id)
      }
      const before = await (await request.get(`/api/binders/mtg/${binder.id}`, { headers })).json()
      const fillable = before.summary.fillable_count as number
      expect(fillable).toBeGreaterThanOrEqual(2)
      const reserved = before.summary.reserved_count as number

      await loginViaUi(page)
      await page.goto(`/binders/mtg/${binder.id}`)
      const callout = page.getByTestId('binder-fill-gaps')
      await expect(callout).toContainText(`${fillable} of your ${reserved} reserved slots`)
      await expect(page.locator('[data-reserved][data-fillable]').first()).toBeVisible()
      await callout.getByRole('button', { name: `Fill ${fillable} gaps` }).click()

      const dialog = page.getByRole('dialog')
      await expect(dialog).toContainText('Nothing is added to or removed from your collection.')
      await dialog.getByRole('button', { name: `Fill ${fillable} gaps` }).click()

      await expect(page.getByText(`Filled ${fillable} gaps from your collection`)).toBeVisible()
      await expect(callout).toBeHidden()
      const after = await (await request.get(`/api/binders/mtg/${binder.id}`, { headers })).json()
      expect(after.summary.reserved_count).toBe(reserved - fillable)
      expect(after.summary.fillable_count).toBe(0)
    } finally {
      await request.delete(`/api/binders/mtg/${binder.id}`, { headers })
      for (const id of added) {
        await request.post(`/api/collection/mtg/cards/${id}/adjust`, {
          headers,
          data: { quantity_delta: -1 },
        })
      }
    }
  })
})

/*
 * A cover pocket is just a pocket: aimed at it, the picker's "Leave a gap" mode reserves that
 * pocket (an explicit position — "Leave gaps" alone never reaches the cover), the cover draws it
 * as a ghost, and its menu clears it.
 */
test.describe('binder cover gaps', () => {
  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), 'API not reachable; skipping')
    test.skip(
      !(await seededAccountExists(request)),
      'seeded e2e account unavailable (API not running with SEED_DUMMY_DATA)',
    )
  })

  test('a gap is reserved on a cover pocket, shown there and cleared', async ({
    page,
    request,
  }) => {
    const login = await request.post('/api/auth/login', {
      data: { email: SEEDED_EMAIL, password: SEEDED_PASSWORD },
    })
    const token = (await login.json()).access_token as string
    const headers = { authorization: `Bearer ${token}` }
    const created = await request.post('/api/binders/mtg', {
      headers,
      data: { name: `Cover gaps ${Date.now()}`, linked: false, cover_slots: 2 },
    })
    expect(created.ok()).toBe(true)
    const binderId = (await created.json()).id as number

    try {
      await loginViaUi(page)
      await page.goto(`/binders/mtg/${binderId}`)
      const cover = page.getByTestId('binder-cover-page')
      await expect(cover).toBeVisible()

      // "Leave gaps" with no pocket chosen aims at the pages, never the cover.
      await page.getByRole('button', { name: 'Leave gaps' }).click()
      const dialog = page.getByRole('dialog')
      await expect(dialog.getByText('Next gap goes in slot 1 (page 1).')).toBeVisible()
      await page.keyboard.press('Escape')

      // Aimed at cover pocket 2, the gap mode reserves that pocket.
      await cover.getByRole('button', { name: 'Add a card to Cover pocket 2' }).click()
      await dialog.getByRole('button', { name: 'Leave a gap' }).click()
      await expect(dialog.getByText('Next gap goes on the cover, pocket 2.')).toBeVisible()
      await dialog.getByLabel('Search cards').fill('Drake')
      await dialog
        .getByRole('button', { name: /^Reserve a gap for .*Drake/ })
        .first()
        .click()
      await expect(dialog.getByText(/^Reserved cover pocket 2 for .*Drake\.$/)).toBeVisible()
      // The run steps round the cover to its next free pocket.
      await expect(dialog.getByText('Next gap goes on the cover, pocket 1.')).toBeVisible()
      await page.keyboard.press('Escape')

      const ghost = cover.locator('[data-slot-position="-2"] [data-reserved]')
      await expect(ghost).toBeVisible()
      await expect(
        cover.getByRole('button', { name: 'Add a card to Cover pocket 1' }),
      ).toBeVisible()
      await ghost.click()
      await page.getByRole('menuitem', { name: 'Clear gap' }).click()
      await expect(page.locator('[data-reserved]')).toHaveCount(0)
      await expect(
        cover.getByRole('button', { name: 'Add a card to Cover pocket 2' }),
      ).toBeVisible()
    } finally {
      await request.delete(`/api/binders/mtg/${binderId}`, { headers })
    }
  })
})

/*
 * Rearranging: a card picked up with "Move…" in Insert mode lands on the clicked pocket and the
 * cards between shift along; rearrange mode selects a run (Shift-click) and removes it, closing
 * the pockets up, after the exact-count confirmation.
 */
test.describe('binder rearranging', () => {
  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), 'API not reachable; skipping')
    test.skip(
      !(await seededAccountExists(request)),
      'seeded e2e account unavailable (API not running with SEED_DUMMY_DATA)',
    )
  })

  test('inserts a card and removes a run with close-up', async ({ page, request }) => {
    const token = await apiToken(request)
    const headers = { Authorization: `Bearer ${token}` }
    const created = await request.post('/api/binders/mtg', {
      headers,
      data: {
        name: `Rearrange ${Date.now()}`,
        linked: false,
        import: { source: { kind: 'set', code: 'dmu' }, fill: 'all' },
      },
    })
    expect(created.ok()).toBe(true)
    const binder = await created.json()
    const cardAt = (b: { slots: { position: number; card: { id: string } | null }[] }) =>
      new Map(b.slots.map((s) => [s.position, s.card?.id ?? null]))
    const before = cardAt(binder)
    const read = async () =>
      cardAt(await (await request.get(`/api/binders/mtg/${binder.id}`, { headers })).json())
    try {
      await loginViaUi(page)
      await page.goto(`/binders/mtg/${binder.id}`)

      // Insert mode: slot 5's card goes to slot 2, slots 2–4 shift along one.
      await page.locator('[data-slot-position="4"] [aria-label$=", actions"]').click()
      await page.getByRole('menuitem', { name: 'Move…' }).click()
      const banner = page.getByTestId('binder-move-banner')
      await banner.getByRole('button', { name: 'Insert', exact: true }).click()
      await page.getByRole('button', { name: 'Insert here — Slot 2', exact: true }).click()
      await expect(banner).toBeHidden()
      await expect.poll(async () => (await read()).get(1)).toBe(before.get(4))
      const inserted = await read()
      expect(inserted.get(2)).toBe(before.get(1))
      expect(inserted.get(4)).toBe(before.get(3))

      // Rearrange mode: select slots 1–3 and remove them, closing up.
      await page.getByRole('button', { name: 'Rearrange' }).click()
      const bar = page.getByTestId('binder-arrange-bar')
      await page.locator('[data-slot-position="0"] [data-select]').click()
      await page.locator('[data-slot-position="2"] [data-select]').click({ modifiers: ['Shift'] })
      await expect(bar).toContainText('3 selected')
      await bar.getByRole('button', { name: 'Remove & close up' }).click()
      const dialog = page.getByRole('dialog')
      await expect(dialog).toContainText('Remove 3 cards?')
      await dialog.getByRole('button', { name: 'Remove & close up' }).click()
      await expect(page.getByText('Removed 3 cards, closed up 3 pockets.')).toBeVisible()
      const after = await read()
      expect(after.size).toBe(inserted.size - 3)
      expect(after.get(0)).toBe(inserted.get(3))
    } finally {
      await request.delete(`/api/binders/mtg/${binder.id}`, { headers })
    }
  })
})
