/*
 * The binder form's page-layout steppers stay put: the page miniature beside them is drawn in
 * a fixed box and the "cards per page" count has its own line, so stepping rows/columns from
 * the minimum to the maximum (and back) never moves a stepper button or resizes the dialog.
 * And the "add cards" picker — near full-screen on a phone or a folded foldable, so there's
 * almost no overlay to tap — keeps a visible Close button inside the viewport.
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

async function accessToken(request: APIRequestContext): Promise<string> {
  const res = await request.post('/api/auth/login', {
    data: { email: SEEDED_EMAIL, password: SEEDED_PASSWORD },
  })
  expect(res.ok()).toBe(true)
  return (await res.json()).access_token as string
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

test.describe('binder card picker', () => {
  // A foldable's folded cover screen: the picker covers nearly all of it.
  test.use({ viewport: { width: 344, height: 882 }, hasTouch: true })

  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), 'API not reachable; skipping')
    test.skip(
      !(await seededAccountExists(request)),
      'seeded e2e account unavailable (API not running with SEED_DUMMY_DATA)',
    )
  })

  test('a small screen can see and tap the Close button', async ({ page, request }) => {
    const token = await accessToken(request)
    const res = await request.post('/api/binders/mtg', {
      headers: { Authorization: `Bearer ${token}` },
      data: { name: `Picker close ${Date.now()}`, linked: false },
    })
    expect(res.ok()).toBe(true)
    const binder = (await res.json()) as { id: number }

    try {
      await loginViaUi(page)
      await page.goto(`/binders/mtg/${binder.id}`)
      await page.getByRole('button', { name: 'Add cards' }).first().click()

      const dialog = page.getByRole('dialog')
      await expect(dialog.getByRole('heading', { name: /Add cards to/ })).toBeVisible()
      await dialog.evaluate((el) =>
        Promise.all(
          el
            .getAnimations({ subtree: true })
            .map((a: { finished: Promise<unknown> }) => a.finished),
        ),
      )

      const close = dialog.getByRole('button', { name: 'Close' })
      await expect(close).toBeVisible()
      // Wholly on screen — not clipped by a panel taller than the visible viewport.
      const box = await boxOf(close)
      const viewport = page.viewportSize()!
      expect(box.x).toBeGreaterThanOrEqual(0)
      expect(box.y).toBeGreaterThanOrEqual(0)
      expect(box.x + box.width).toBeLessThanOrEqual(viewport.width)
      expect(box.y + box.height).toBeLessThanOrEqual(viewport.height)
      // Opening still lands in the search box, not on the X.
      await expect(dialog.getByRole('textbox', { name: 'Search cards' })).toBeFocused()

      await close.tap()
      await expect(dialog).toBeHidden()
    } finally {
      await request.delete(`/api/binders/mtg/${binder.id}`, {
        headers: { Authorization: `Bearer ${token}` },
      })
    }
  })
})
