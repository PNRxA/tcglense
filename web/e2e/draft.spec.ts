// The API-reachability skip is this suite's convention (see security.spec.ts).
/* eslint-disable playwright/no-skipped-test */
import { test, expect, type APIRequestContext } from '@playwright/test'

// The draft table's happy path against a seeded API (`SEED_DUMMY_DATA=true`): sign in as the
// seeded account, start a 2-player × 1-pack draft of the dummy Play Booster (product 900002),
// pick through to the end, and save the pool as a deck. Skips — like every API-backed spec —
// when the API isn't up, so a bare `npm run test:e2e` stays green without testing anything.

async function apiReachable(request: APIRequestContext): Promise<boolean> {
  try {
    const res = await request.get('/api/ready')
    return res.ok()
  } catch {
    return false
  }
}

test('draft a pack against a bot and save the pool as a deck', async ({ page, request }) => {
  test.skip(!(await apiReachable(request)), 'API not reachable; the draft e2e needs the backend')
  test.setTimeout(90_000)

  await page.goto('/login')
  await page.locator('#email').fill('e2e@tcglense.test')
  await page.locator('#password').fill('password123')
  await page.getByRole('button', { name: 'Sign in' }).click()
  await page.waitForURL((url) => !url.pathname.startsWith('/login'))

  // The pack opener's link preselects the product (`?draft_product=`, never `?product=`).
  await page.goto('/tools/mtg/draft?draft_product=900002')
  await expect(page.getByText('Drafting', { exact: false })).toBeVisible()
  await page.getByTestId('draft-players').selectOption('2')
  await page.getByTestId('draft-packs').selectOption('1')
  await page.getByRole('button', { name: 'Start the draft' }).click()
  await page.waitForURL(/\/tools\/mtg\/draft\/\d+$/)

  // Two seats × one 12-card dummy Play Booster: the packs pass until both are empty, so the
  // user makes 12 picks — select, then pick each time; the header moves on after each.
  const progress = page.getByTestId('draft-progress')
  for (let pick = 1; pick < 12; pick += 1) {
    await page.getByTestId('draft-pack-card-0').click()
    await page.getByTestId('draft-pick-button').click()
    await expect(progress).toHaveText(`Pack 1 of 1 · pick ${pick + 1}`)
  }
  await page.getByTestId('draft-pack-card-0').click()
  await page.getByTestId('draft-pick-button').click()
  await expect(page.getByTestId('draft-complete')).toBeVisible()
  await expect(page.getByText('What the bots drafted')).toBeVisible()

  await page.getByRole('button', { name: 'Save deck' }).click()
  await expect(page.getByText('Saved as')).toBeVisible()
  await expect(page.getByTestId('draft-play-button')).toBeEnabled()
})
