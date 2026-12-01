import { chromium } from "playwright-core";

const BASE = "http://127.0.0.1:5183";
const SHOTS = "D:/wwwroot/base-admin/.dev/shots-soybean";
const TEST_USER = `uitest${process.pid}`;
const browser = await chromium.launch({
  executablePath: process.env.UI_EDGE ?? "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  headless: true,
});
const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, locale: "zh-CN" });
const errors = [];
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  const text = message.text();
  if (message.type() === "error" && !text.includes("401")) errors.push(text.slice(0, 200));
});

async function login() {
  await page.goto(`${BASE}/login`, { waitUntil: "networkidle" });
  const inputs = page.locator("form input");
  await inputs.nth(0).fill("admin");
  await inputs.nth(1).fill("Admin12345");
  await page.locator('form button[type="submit"], form button').filter({ hasText: "登录" }).last().click();
  await page.waitForURL((url) => !url.pathname.includes("/login"), { timeout: 20000 });
  await page.waitForTimeout(1200);
}

async function confirmDialog() {
  await page.locator(".n-dialog button").last().click();
  await page.waitForTimeout(700);
}

try {
  await login();

  await page.goto(`${BASE}/system/users`, { waitUntil: "networkidle" });
  await page.waitForTimeout(800);
  await page.getByRole("button", { name: /新建/ }).click();
  const drawer = page.locator(".n-drawer").last();
  await drawer.locator("input").nth(0).fill(TEST_USER);
  await drawer.locator('input[type="password"]').fill("UiTest12345");
  await drawer.getByRole("button", { name: "保存" }).click();
  await page.waitForTimeout(1200);
  await page.getByText(TEST_USER, { exact: true }).first().waitFor({ timeout: 10000 });

  const row = page.locator("tr", { hasText: TEST_USER }).first();
  await row.getByRole("button", { name: "删除" }).click();
  await confirmDialog();
  await page.waitForTimeout(800);
  if (await page.getByText(TEST_USER, { exact: true }).count()) throw new Error("user not deleted");

  await page.goto(`${BASE}/system/roles`, { waitUntil: "networkidle" });
  await page.waitForTimeout(700);
  await page.locator("tr", { hasText: "Administrator" }).first().getByRole("button", { name: "编辑" }).click();
  const roleDrawer = page.locator(".n-drawer").last();
  await page.waitForTimeout(500);
  await roleDrawer.locator(".n-tree .n-checkbox").first().click();
  await roleDrawer.getByRole("button", { name: "保存" }).click();
  await page.waitForTimeout(1000);

  await page.goto(`${BASE}/biz/orders`, { waitUntil: "networkidle" });
  await page.waitForTimeout(700);
  await page.locator("tr", { hasText: "Sample order" }).first().getByRole("button", { name: "删除" }).click();
  await confirmDialog();
  await page.waitForTimeout(700);
  await page.getByRole("button", { name: "回收站" }).click();
  await page.waitForTimeout(900);
  await page.locator(".n-modal").getByRole("button", { name: "恢复" }).first().click();
  await page.waitForTimeout(900);
  await page.keyboard.press("Escape");
  await page.waitForTimeout(600);
  await page.getByText("Sample order", { exact: false }).first().waitFor({ timeout: 10000 });

  await page.goto(`${BASE}/dashboard`, { waitUntil: "networkidle" });
  await page.waitForTimeout(800);
  await page.locator(".lucide-moon").first().click();
  await page.waitForTimeout(400);
  const dark = await page.evaluate(() => document.documentElement.classList.contains("dark"));
  if (!dark) throw new Error("dark mode not applied");

  console.log("Soybean CRUD checks passed");
} catch (error) {
  console.error("SOYBEAN CHECK FAILED:", error.message);
  await page.screenshot({ path: `${SHOTS}/crud-fail.png`, fullPage: true });
  process.exitCode = 1;
} finally {
  if (errors.length) console.log("console errors:", [...new Set(errors)].slice(0, 5));
  await browser.close();
}
