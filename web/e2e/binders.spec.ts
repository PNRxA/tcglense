/*
 * The binder form's page-layout steppers stay put: the page miniature beside them is drawn in
 * a fixed box and the "cards per page" count has its own line, so stepping rows/columns from
 * the minimum to the maximum (and back) never moves a stepper button or resizes the dialog.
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
import { test, expect, type APIRequestContext, type Locator, type Page } from "@playwright/test";

// The verified account seeded by SEED_DUMMY_DATA (api/src/tasks.rs).
const SEEDED_EMAIL = "e2e@tcglense.test";
const SEEDED_PASSWORD = "password123";

async function apiReachable(request: APIRequestContext): Promise<boolean> {
  try {
    const res = await request.get("/api/ready");
    return res.ok();
  } catch {
    return false;
  }
}

async function seededAccountExists(request: APIRequestContext): Promise<boolean> {
  const res = await request.post("/api/auth/login", {
    data: { email: SEEDED_EMAIL, password: SEEDED_PASSWORD },
  });
  return res.ok();
}

async function loginViaUi(page: Page) {
  await page.goto("/login");
  await page.locator("#email").fill(SEEDED_EMAIL);
  await page.locator("#password").fill(SEEDED_PASSWORD);
  await page.getByRole("button", { name: /sign in/i }).click();
  // Signing in straight from /login (no ?redirect=) lands on the homepage.
  await expect(page).toHaveURL(/\/$/);
}

async function boxOf(locator: Locator) {
  const box = await locator.boundingBox();
  expect(box).not.toBeNull();
  return box!;
}

test.describe("binder form", () => {
  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), "API not reachable; skipping");
    test.skip(
      !(await seededAccountExists(request)),
      "seeded e2e account unavailable (API not running with SEED_DUMMY_DATA)",
    );
  });

  test("the page-layout steppers never move as rows and columns change", async ({ page }) => {
    await loginViaUi(page);
    await page.goto("/binders/mtg");
    // An empty shelf offers the button twice (header + empty state); either opens the form.
    await page
      .getByRole("button", { name: /new binder/i })
      .first()
      .click();

    const dialog = page.getByRole("dialog");
    await expect(dialog.getByRole("heading", { name: "New binder" })).toBeVisible();

    const steppers = {
      fewerRows: dialog.getByRole("button", { name: "Fewer rows" }),
      moreRows: dialog.getByRole("button", { name: "More rows" }),
      fewerCols: dialog.getByRole("button", { name: "Fewer columns" }),
      moreCols: dialog.getByRole("button", { name: "More columns" }),
    };
    const count = dialog.getByText(/cards per page/);

    // Let the dialog's open animation settle before measuring.
    await dialog.evaluate((el) =>
      Promise.all(
        el.getAnimations({ subtree: true }).map((a: { finished: Promise<unknown> }) => a.finished),
      ),
    );

    async function snapshot() {
      return {
        dialog: await boxOf(dialog),
        fewerRows: await boxOf(steppers.fewerRows),
        moreRows: await boxOf(steppers.moreRows),
        fewerCols: await boxOf(steppers.fewerCols),
        moreCols: await boxOf(steppers.moreCols),
      };
    }
    const before = await snapshot();

    async function stepUntilDisabled(button: Locator) {
      while (await button.isEnabled()) {
        await button.click();
        expect(await snapshot()).toEqual(before);
      }
    }

    // Down to 1 × 1, up to 6 × 6 (passing 1 × 6 and 6 × 6), down again (passing 6 × 1).
    await stepUntilDisabled(steppers.fewerRows);
    await stepUntilDisabled(steppers.fewerCols);
    await expect(count).toHaveText("1 cards per page");
    await stepUntilDisabled(steppers.moreCols);
    await stepUntilDisabled(steppers.moreRows);
    await expect(count).toHaveText("36 cards per page");
    await stepUntilDisabled(steppers.fewerCols);
    await stepUntilDisabled(steppers.fewerRows);
    await expect(count).toHaveText("1 cards per page");
  });
});

test.describe("binder cover", () => {
  test.beforeEach(async ({ request }) => {
    test.skip(!(await apiReachable(request)), "API not reachable; skipping");
    test.skip(
      !(await seededAccountExists(request)),
      "seeded e2e account unavailable (API not running with SEED_DUMMY_DATA)",
    );
  });

  test("a card on the cover shows on the cover and the shelf; shrinking is refused", async ({
    page,
  }) => {
    const name = `Cover e2e ${Date.now()}`;
    await loginViaUi(page);
    await page.goto("/binders/mtg");
    await page
      .getByRole("button", { name: /new binder/i })
      .first()
      .click();
    const dialog = page.getByRole("dialog");
    await dialog.locator("#binder-name").fill(name);
    await dialog.getByRole("button", { name: "More cover pockets" }).click();
    await dialog.getByRole("button", { name: "More cover pockets" }).click();
    await expect(dialog.getByTestId("cover-slots-value")).toHaveText("2");
    await dialog.getByRole("radio", { name: /standalone/i }).click();
    await dialog.getByRole("button", { name: "Create binder" }).click();

    // A binder with a cover opens on it.
    await expect(page).toHaveURL(/\/binders\/mtg\/\d+$/);
    const cover = page.getByTestId("binder-cover-page");
    await expect(cover).toBeVisible();
    await expect(cover.getByRole("heading", { name })).toBeVisible();
    await expect(page.getByText("Cover", { exact: true })).toBeVisible();

    // Aim the picker at cover pocket 1 and place a card there.
    await cover.getByRole("button", { name: "Add a card to Cover pocket 1" }).click();
    const picker = page.getByRole("dialog");
    await expect(picker.getByText("Next card goes on the cover, pocket 1.")).toBeVisible();
    await picker.getByRole("textbox", { name: "Search cards" }).fill("Dummy Black Golem");
    await picker
      .getByRole("button", { name: /^Add Dummy Black Golem/ })
      .first()
      .click();
    await expect(picker.getByText(/Added Dummy Black Golem to cover pocket 1\./)).toBeVisible();
    await expect(picker.getByText("Next card goes on the cover, pocket 2.")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(
      cover.getByRole("button", { name: /Dummy Black Golem — Cover pocket 1, actions/ }),
    ).toBeVisible();

    // Turning on reaches page 1 (an explicit ?page=1), and back to the cover.
    await page.getByRole("button", { name: "Next page" }).click();
    await expect(page).toHaveURL(/\?page=1$/);
    await expect(cover).toBeHidden();
    await page.getByRole("button", { name: "Previous page" }).click();
    await expect(cover).toBeVisible();

    // Shrinking the cover below the filled pocket is refused, the server's words shown.
    await page.getByRole("button", { name: "Edit" }).click();
    const edit = page.getByRole("dialog");
    await edit.getByRole("button", { name: "Fewer cover pockets" }).click();
    await edit.getByRole("button", { name: "Fewer cover pockets" }).click();
    await edit.getByRole("button", { name: "Save" }).click();
    await expect(edit.getByText(/cover pocket 1 .* still holds a card/)).toBeVisible();
    await page.keyboard.press("Escape");

    // The shelf tile shows the cover's display window, the card in its pocket.
    await page.goto("/binders/mtg");
    const tile = page.getByRole("link", { name: new RegExp(`^${name}`) });
    const window = tile.getByTestId("binder-cover-window");
    await expect(window).toBeVisible();
    await expect(window.locator("[data-cover-pocket]")).toHaveCount(2);
    // Pocket 1 holds the card; pocket 2 is drawn as an empty window.
    await expect(window.locator('[data-cover-pocket="1"] .border-dashed')).toHaveCount(0);
    await expect(window.locator('[data-cover-pocket="2"] .border-dashed')).toHaveCount(1);

    // Tidy up: delete the binder.
    await tile.click();
    await page.getByRole("button", { name: "Delete binder" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Delete binder" }).click();
    await expect(page).toHaveURL(/\/binders\/mtg$/);
  });
});
