/*
 * The market trends page, end to end against the seeded catalog: the singles view with its
 * movers (five a side until "Show more"), breakdowns and sets; the window, ranking and
 * Singles/Sealed toggles moving the URL; the total market value beside the compared value; and
 * the empty state for a window the seeded history (365 days) can't reach.
 *
 * Needs the API running with the offline dummy catalog (SEED_DUMMY_DATA) — see
 * security.spec.ts for why readiness, not liveness, is the gate. Without an API the
 * specs skip rather than fail.
 */
/* eslint-disable playwright/no-skipped-test */
import { test, expect, type APIRequestContext } from '@playwright/test'

async function apiReachable(request: APIRequestContext): Promise<boolean> {
  try {
    const res = await request.get('/api/ready')
    return res.ok()
  } catch {
    return false
  }
}

test.describe('market trends', () => {
  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), 'API not reachable; skipping')
  })

  test('is reachable from the hub and shows the singles market', async ({ page }) => {
    await page.goto('/trends')
    await page.getByRole('link', { name: /Magic: The Gathering/ }).click()
    await expect(page).toHaveURL(/\/trends\/mtg$/)
    await expect(page.getByRole('heading', { level: 1 })).toContainText('market trends')
    await expect(page.getByText(/compared with/)).toBeVisible()
    // The window-independent total sits beside the window's compared value, with why they differ.
    await expect(page.getByText('Total market value')).toBeVisible()
    await expect(page.getByText(/^Compared value covers .+ priced printings/)).toBeVisible()
    await expect(page.getByRole('heading', { name: 'Biggest movers' })).toBeVisible()
    await expect(page.getByRole('heading', { name: 'By rarity' })).toBeVisible()
    await expect(page.getByRole('heading', { name: 'By price tier' })).toBeVisible()
    // The seed's base set is the one set with enough priced printings to rank.
    await expect(page.getByRole('link', { name: /Dummy Base Set/ })).toBeVisible()
  })

  test('keeps the view in the URL', async ({ page }) => {
    await page.goto('/trends/mtg')
    await page.getByRole('group', { name: 'Trend window' }).getByRole('button', { name: '30D' }).click()
    await expect(page).toHaveURL(/window=month/)
    await page.getByRole('button', { name: '% change' }).click()
    await page.getByRole('button', { name: '$5+' }).click()
    await expect(page).toHaveURL(/rank=pct/)
    await expect(page).toHaveURL(/min=5/)
    await expect(page.getByText(/worth at least \$5\.00/)).toBeVisible()

    await page.getByRole('button', { name: 'Sealed', exact: true }).click()
    await expect(page).toHaveURL(/kind=sealed/)
    await expect(page.getByText(/^Compared value covers .+ priced products/)).toBeVisible()
    await expect(page.getByRole('heading', { name: 'By rarity' })).toHaveCount(0)
  })

  test('shows five movers a side until "Show more" expands them', async ({ page }) => {
    await page.goto('/trends/mtg')
    const movers = page.locator('section').filter({
      has: page.getByRole('heading', { name: 'Biggest movers' }),
    })
    const gainers = movers
      .locator('section')
      .filter({ has: page.getByRole('heading', { name: 'Gainers' }) })
      .getByRole('listitem')
    // The seed moves far more than five printings a week, so a side rests at five rows.
    await expect(gainers).toHaveCount(5)
    const more = movers.getByRole('button', { name: 'Show more' })
    await expect(more).toHaveAttribute('aria-expanded', 'false')
    await more.click()
    await expect(movers.getByRole('button', { name: 'Show less' })).toHaveAttribute(
      'aria-expanded',
      'true',
    )
    await expect.poll(() => gainers.count()).toBeGreaterThan(5)
    // Expansion is not URL state, and a window change collapses it again.
    await expect(page).toHaveURL(/\/trends\/mtg$/)
    await page.getByRole('group', { name: 'Trend window' }).getByRole('button', { name: '30D' }).click()
    await expect(page).toHaveURL(/window=month/)
    await expect(movers.getByRole('button', { name: 'Show more' })).toBeVisible()
    await expect(gainers).toHaveCount(5)
  })

  test('says when the history does not reach the window', async ({ page }) => {
    await page.goto('/trends/mtg?window=year')
    await expect(page.getByText('Not enough price history for this window yet.')).toBeVisible()
    // The total doesn't depend on the window, so it is still there.
    await expect(page.getByText('Total market value')).toBeVisible()
    await page.getByRole('button', { name: 'Show the last 7 days' }).click()
    await expect(page).toHaveURL(/\/trends\/mtg$/)
    await expect(page.getByRole('heading', { name: 'Biggest movers' })).toBeVisible()
  })
})
