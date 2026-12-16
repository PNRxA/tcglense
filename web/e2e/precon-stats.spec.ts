/*
 * The precon catalog stats page, end to end against the seeded catalog (five precons, two
 * with an MSRP to compare against): reachable from the precon landing and the game's stats
 * landing (a `STATS_PAGES` tile, the trail leading back), every section rendered,
 * the MSRP coverage said with its unknown buckets, and an unknown game answering not-found.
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

test.describe('precon stats', () => {
  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), 'API not reachable; skipping')
  })

  test('is reachable from the precon landing and shows every section', async ({ page }) => {
    await page.goto('/decks/mtg/precons')
    await page.getByRole('link', { name: 'Stats' }).click()
    await expect(page).toHaveURL(/\/stats\/mtg\/precons$/)
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Preconstructed decks')
    for (const name of [
      'Cards in the most precons',
      'Precons over time',
      'Estimated value vs MSRP',
      'Colour identity spread',
      'Most valuable cards in precons',
    ]) {
      await expect(page.getByRole('heading', { name, exact: true })).toBeVisible()
    }
    // The comparison's reach comes with its unknown buckets, never implied to be zero.
    await expect(page.getByText(/^\d+ of 5 decks can be compared\.$/)).toBeVisible()
    await expect(page.getByText(/with no linked sealed product/)).toBeVisible()
    await expect(page.getByRole('table')).toBeVisible()
  })

  test('is a tile on the game\'s stats landing, with the stats trail back', async ({ page }) => {
    await page.goto('/stats/mtg')
    await page.locator('[data-stats-page="precons"]').click()
    await expect(page).toHaveURL(/\/stats\/mtg\/precons$/)
    const trail = page.getByRole('navigation', { name: 'Breadcrumb' })
    await expect(trail.getByRole('link', { name: 'Statistics' })).toHaveAttribute('href', '/stats')
    await expect(page.getByRole('link', { name: 'Browse preconstructed decks' })).toHaveAttribute(
      'href',
      '/decks/mtg/precons',
    )
  })

  test('says an unknown game is not found', async ({ page }) => {
    await page.goto('/stats/no-such-game/precons')
    await expect(
      page.getByText("There's no game called “no-such-game” in the catalog."),
    ).toBeVisible()
  })
})
