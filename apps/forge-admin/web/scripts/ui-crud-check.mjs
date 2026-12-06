import {
  defaultCredentials,
  defaultShotsDir,
  launchBrowser,
  path,
} from "./browser.mjs";

const { base: BASE } = defaultCredentials();
const SHOTS = defaultShotsDir();
const TEST_USER = `uitest${process.pid}`;
await (await import("node:fs/promises")).mkdir(SHOTS, { recursive: true });
const browser = await launchBrowser();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, locale: "zh-CN" });
const errors = [];
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  const text = message.text();
  if (message.type() === "error" && !text.includes("401") && !text.includes("findDOMNode")) {
    errors.push(text.slice(0, 200));
  }
});

async function login() {
  await page.goto(`${BASE}/login`, { waitUntil: "networkidle" });
  const inputs = page.locator("form input");
  await inputs.nth(0).fill("admin");
  await inputs.nth(1).fill("Admin12345");
  await page.locator('button[type="submit"]').click();
  await page.waitForURL((url) => !url.pathname.includes("/login"), { timeout: 20000 });
  await page.waitForTimeout(800);
}

async function confirmOk() {
  const ok = page.locator(".ant-modal-confirm-btns .ant-btn-primary, .ant-modal-footer .ant-btn-primary");
  await ok.last().click();
  await page.waitForTimeout(700);
}

async function drawerOk() {
  await page
    .locator(".ant-drawer-content")
    .last()
    .getByRole("button", { name: /保\s*存/ })
    .click();
  await page.waitForTimeout(900);
}

function formItem(scope, label) {
  return scope.locator(".ant-form-item").filter({ hasText: label }).first();
}

async function expectText(text) {
  await page.waitForTimeout(500);
  const visible = await page.getByText(text, { exact: false }).first().isVisible().catch(() => false);
  if (!visible) throw new Error(`missing text: ${text}`);
}

try {
  await login();

  // ---- users: create / edit / reset password / delete ----
  await page.goto(`${BASE}/system/users`, { waitUntil: "networkidle" });
  await page.waitForTimeout(800);
  await page.getByRole("button", { name: /新建/ }).click();
  const drawer = page.locator(".ant-drawer-content").last();
  await formItem(drawer, "用户名").locator("input").fill(TEST_USER);
  await formItem(drawer, "密码").locator("input").fill("UiTest12345");
  await drawerOk();
  await expectText(TEST_USER);

  const row = page.locator("tr", { hasText: TEST_USER }).first();
  await row.getByRole("button", { name: /编辑/ }).click();
  await page.waitForTimeout(500);
  const editDrawer = page.locator(".ant-drawer-content").last();
  await formItem(editDrawer, "状态").locator(".ant-select").click();
  await page.locator(".ant-select-item-option").filter({ hasText: "禁用" }).last().click();
  await drawerOk();
  await page.waitForTimeout(600);

  const row2 = page.locator("tr", { hasText: TEST_USER }).first();
  await row2.getByRole("button", { name: /重置密码/ }).click();
  const resetModal = page.locator(".ant-modal-content").last();
  await formItem(resetModal, "新密码").locator("input").fill("UiTest67890");
  await resetModal.getByRole("button", { name: /重置密码/ }).click();
  await page.waitForTimeout(900);

  const row3 = page.locator("tr", { hasText: TEST_USER }).first();
  await row3.getByRole("button", { name: /删除/ }).click();
  await confirmOk();
  await page.waitForTimeout(800);
  const stillThere = await page.getByText(TEST_USER, { exact: true }).count();
  if (stillThere > 1) throw new Error("user delete did not remove the row");

  // ---- roles: menu access assignment ----
  await page.goto(`${BASE}/system/roles`, { waitUntil: "networkidle" });
  await page.waitForTimeout(700);
  await page.locator("tr", { hasText: "Administrator" }).first().getByRole("button", { name: /编辑/ }).click();
  const roleDrawer = page.locator(".ant-drawer-content").last();
  const firstCheckbox = roleDrawer.locator(".ant-tree-checkbox").first();
  await firstCheckbox.click();
  await drawerOk();
  await page.waitForTimeout(900);
  const countText = await page.locator("tr", { hasText: "Administrator" }).first().innerText();
  if (!/\b[1-9]\d*\b/.test(countText)) throw new Error("role menu_ids count did not update");

  // ---- orders: soft delete + recycle restore ----
  await page.goto(`${BASE}/biz/orders`, { waitUntil: "networkidle" });
  await page.waitForTimeout(700);
  const orderRow = page.locator("tr", { hasText: "Sample order" }).first();
  await orderRow.getByRole("button", { name: /删除/ }).click();
  await confirmOk();
  await page.waitForTimeout(700);
  await page.getByRole("button", { name: /回收站/ }).click();
  await page.waitForTimeout(800);
  const recycle = page.locator(".ant-drawer-content").last();
  await recycle.getByRole("button", { name: /恢\s*复/ }).first().click();
  await page.waitForTimeout(900);
  await page.locator(".ant-drawer-close").last().click();
  await page.waitForTimeout(500);
  await expectText("Sample order");

  // ---- theme + language ----
  await page.goto(`${BASE}/dashboard`, { waitUntil: "networkidle" });
  await page.waitForTimeout(500);
  await page.locator(".fa-topbar .anticon-setting").click();
  await page.waitForTimeout(400);
  await page.getByText("深色", { exact: true }).click();
  await page.waitForTimeout(500);
  const theme = await page.evaluate(() => document.documentElement.dataset.theme);
  if (theme !== "dark") throw new Error(`theme not applied: ${theme}`);
  await page.getByText("浅色", { exact: true }).click();
  await page.waitForTimeout(300);

  console.log("CRUD checks passed");
} catch (error) {
  console.error("CRUD CHECK FAILED:", error.message);
  await page.screenshot({ path: path.join(SHOTS, "crud-fail.png"), fullPage: true });
  process.exitCode = 1;
} finally {
  if (errors.length) {
    console.log("console errors:", [...new Set(errors)].slice(0, 5));
  }
  await browser.close();
}
