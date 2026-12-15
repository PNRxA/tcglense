// The API-reachability skip is this suite's convention (see security.spec.ts).
/* eslint-disable playwright/no-skipped-test */
import { test, expect, type APIRequestContext } from "@playwright/test";

// The draft table's happy path against a seeded API (`SEED_DUMMY_DATA=true`): sign in as the
// seeded account, start a 2-player × 1-pack draft of the dummy Play Booster (product 900002),
// pick through to the end, and save the pool as a deck. Skips — like every API-backed spec —
// when the API isn't up, so a bare `npm run test:e2e` stays green without testing anything.
//
// It starts and ends by deleting the seeded account's drafts (and the decks they were saved
// as), so a run that failed half-way — a CI retry on the same API and DB, or a local DB that
// persists between runs — never leaves rows that trip the next one (a second "Drafting" chip,
// the 20-draft cap). Chromium only: the browsers would otherwise race on that one account.

const SEEDED_EMAIL = "e2e@tcglense.test";
const SEEDED_PASSWORD = "password123";
const DRAFTS = "/api/tools/mtg/draft/sessions";

async function apiReachable(request: APIRequestContext): Promise<boolean> {
  try {
    const res = await request.get("/api/ready");
    return res.ok();
  } catch {
    return false;
  }
}

/**
 * Delete every draft of the seeded account, the deck each was last saved as, and the play
 * rooms "Play against the bots" opened for them (labelled "<product> draft").
 */
async function clearDrafts(request: APIRequestContext): Promise<void> {
  const login = await request.post("/api/auth/login", {
    data: { email: SEEDED_EMAIL, password: SEEDED_PASSWORD },
  });
  if (!login.ok()) return;
  const headers = { Authorization: `Bearer ${(await login.json()).access_token as string}` };
  const rooms = await request.get("/api/tools/mtg/play/rooms", { headers });
  if (rooms.ok()) {
    for (const room of (await rooms.json()).data as { code: string; label: string }[]) {
      if (room.label.endsWith(" draft")) {
        await request.delete(`/api/tools/mtg/play/rooms/${room.code}`, { headers });
      }
    }
  }
  const list = await request.get(DRAFTS, { headers });
  if (!list.ok()) return;
  const drafts = (await list.json()).data as { id: number; deck_id: number | null }[];
  for (const draft of drafts) {
    if (draft.deck_id !== null)
      await request.delete(`/api/decks/mtg/${draft.deck_id}`, { headers });
    await request.delete(`${DRAFTS}/${draft.id}`, { headers });
  }
}

test.beforeEach(async ({ request, browserName }) => {
  test.skip(browserName !== "chromium", "one seeded account; run once, on chromium");
  test.skip(!(await apiReachable(request)), "API not reachable; the draft e2e needs the backend");
  await clearDrafts(request);
});

test.afterEach(async ({ request, browserName }) => {
  if (browserName === "chromium" && (await apiReachable(request))) await clearDrafts(request);
});

test("draft a pack against a bot and save the pool as a deck", async ({ page }) => {
  test.setTimeout(90_000);

  await page.goto("/login");
  await page.locator("#email").fill(SEEDED_EMAIL);
  await page.locator("#password").fill(SEEDED_PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForURL((url) => !url.pathname.startsWith("/login"));

  // The pack opener's link preselects the product (`?draft_product=`, never `?product=`).
  await page.goto("/tools/mtg/draft?draft_product=900002");
  await expect(page.getByTestId("draft-setup-product")).toContainText("Drafting");
  await page.getByTestId("draft-players").selectOption("2");
  await page.getByTestId("draft-packs").selectOption("1");
  await page.getByRole("button", { name: "Start the draft" }).click();
  await page.waitForURL(/\/tools\/mtg\/draft\/\d+$/);

  // Two seats × one 12-card dummy Play Booster: the packs pass until both are empty, so the
  // user makes 12 picks — select, then pick each time; the header moves on after each.
  const progress = page.getByTestId("draft-progress");
  for (let pick = 1; pick < 12; pick += 1) {
    await page.getByTestId("draft-pack-card-0").click();
    await page.getByTestId("draft-pick-button").click();
    await expect(progress).toHaveText(`Pack 1 of 1 · pick ${pick + 1}`);
  }
  await page.getByTestId("draft-pack-card-0").click();
  await page.getByTestId("draft-pick-button").click();
  await expect(page.getByTestId("draft-complete")).toBeVisible();
  await expect(page.getByText("What the bots drafted")).toBeVisible();

  await page.getByRole("button", { name: "Save deck" }).click();
  await expect(page.getByText("Saved as")).toBeVisible();
  await expect(page.getByTestId("draft-play-button")).toBeEnabled();

  // "Play against the bots": one two-seat room, the drafted deck at the user's seat, and the
  // lobby names the bot deck to ask the assistant for (`?draft=&bot=`).
  await page.getByTestId("draft-play-button").click();
  await page.waitForURL(/\/tools\/mtg\/play\/[A-Z0-9]+\?draft=\d+&bot=1$/);
});
