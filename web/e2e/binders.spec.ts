/*
 * The binder form's page-layout steppers stay put: the page miniature beside them is drawn in
 * a fixed box and the "cards per page" count has its own line, so stepping rows/columns from
 * the minimum to the maximum (and back) never moves a stepper button or resizes the dialog.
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
