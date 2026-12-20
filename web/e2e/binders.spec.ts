/*
 * The binder form's page-layout steppers stay put: the page miniature beside them is drawn in
 * a fixed box and the "cards per page" count has its own line, so stepping rows/columns from
 * the minimum to the maximum (and back) never moves a stepper button or resizes the dialog.
 * And "Fill N gaps": a linked binder that imported a set with gaps, once the collection holds
 * more of the set, fills the gaps from the collection in one confirmed action.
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

async function apiToken(request: APIRequestContext): Promise<string> {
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

test.describe('binder gaps', () => {
  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), 'API not reachable; skipping')
    test.skip(
      !(await seededAccountExists(request)),
      'seeded e2e account unavailable (API not running with SEED_DUMMY_DATA)',
    )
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
