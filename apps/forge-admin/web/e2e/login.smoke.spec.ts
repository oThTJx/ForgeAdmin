import { expect, test } from "@playwright/test";

test("the login shell renders the credential form", async ({ page }) => {
  await page.goto("/login");
  await expect(page.locator('input[autocomplete="username"]')).toBeVisible();
  await expect(page.locator('input[autocomplete="current-password"]')).toBeVisible();
  await expect(page.getByRole("button", { name: /sign in|登录/i })).toBeVisible();
});

test("an unknown route falls back to the shell instead of a blank page", async ({
  page,
}) => {
  await page.goto("/definitely-not-a-route");
  await expect(page.locator("body")).not.toBeEmpty();
});
