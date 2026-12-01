import { chromium } from "playwright-core";
import fs from "node:fs/promises";
import path from "node:path";

const BASE = process.env.UI_BASE ?? "http://127.0.0.1:5180";
const USER = process.env.UI_USER ?? "admin";
const PASS = process.env.UI_PASS ?? "Admin12345";
const EDGE =
  process.env.UI_EDGE ??
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe";
const OUT = process.env.UI_SHOTS ?? "D:/wwwroot/base-admin/.dev/shots";

const ROUTES = [
  ["dashboard", "/dashboard"],
  ["users", "/system/users"],
  ["roles", "/system/roles"],
  ["menus", "/system/menus"],
  ["depts", "/system/depts"],
  ["dicts", "/system/dicts"],
  ["params", "/system/params"],
  ["sessions", "/monitor/sessions"],
  ["login-logs", "/monitor/login-logs"],
  ["audit", "/monitor/audit"],
  ["server", "/monitor/server"],
  ["jobs", "/ops/jobs"],
  ["files", "/ops/files"],
  ["orders", "/biz/orders"],
  ["crm-customers", "/biz/crm/customers"],
  ["crm-contacts", "/biz/crm/contacts"],
  ["crm-opportunities", "/biz/crm/opportunities"],
  ["crm-activities", "/biz/crm/activities"],
  ["crm-products", "/biz/crm/products"],
  ["profile", "/profile"],
];

await fs.mkdir(OUT, { recursive: true });
const browser = await chromium.launch({ executablePath: EDGE, headless: true });
const context = await browser.newContext({
  viewport: { width: 1440, height: 900 },
  locale: "zh-CN",
});
const page = await context.newPage();
const issues = [];
page.on("console", (message) => {
  const text = message.text();
  if (message.type() !== "error") return;
  if (text.includes("401") || text.includes("unauthorized") || text.includes("未登录")) return;
  if (text.includes("findDOMNode") || text.includes("StrictMode") || text.includes("deprecated")) return;
  issues.push(`[console] ${text.slice(0, 180)}`);
});
page.on("pageerror", (error) => issues.push(`[pageerror] ${error.message}`));
page.on("requestfailed", (request) => {
  const reason = request.failure()?.errorText ?? "";
  if (reason.includes("ERR_ABORTED")) return;
  issues.push(`[requestfailed] ${request.method()} ${request.url()} ${reason}`);
});
page.on("response", (response) => {
  if (response.status() >= 500) issues.push(`[http ${response.status()}] ${response.url()}`);
});

await page.goto(`${BASE}/login`, { waitUntil: "networkidle" });
await page.screenshot({ path: path.join(OUT, "login.png"), fullPage: true });

const inputs = page.locator("form input");
await inputs.nth(0).fill(USER);
await inputs.nth(1).fill(PASS);
await page.locator('button[type="submit"]').click();
await page.waitForURL((url) => !url.pathname.includes("/login"), { timeout: 20000 });
await page.waitForLoadState("networkidle");

for (const [name, route] of ROUTES) {
  await page.goto(`${BASE}${route}`, { waitUntil: "networkidle" });
  await page.waitForTimeout(900);
  await page.screenshot({ path: path.join(OUT, `${name}.png`), fullPage: true });
  if (name === "dashboard") {
    await page.screenshot({ path: path.join(OUT, "dashboard-viewport.png") });
  }
}

// Dark mode snapshot of the dashboard.
await page.evaluate(() =>
  localStorage.setItem(
    "forge_theme",
    JSON.stringify({ mode: "dark", primary: "#1677ff", compact: false, nav: "side" }),
  ),
);
await page.goto(`${BASE}/dashboard`, { waitUntil: "networkidle" });
await page.waitForTimeout(900);
await page.screenshot({ path: path.join(OUT, "dashboard-dark.png"), fullPage: true });
await page.evaluate(() => localStorage.removeItem("forge_theme"));

// Mobile login snapshot.
const mobile = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: "zh-CN" });
const mobilePage = await mobile.newPage();
await mobilePage.goto(`${BASE}/login`, { waitUntil: "networkidle" });
await mobilePage.screenshot({ path: path.join(OUT, "login-mobile.png"), fullPage: true });

await browser.close();

console.log(`shots: ${OUT}`);
if (issues.length) {
  console.log(`issues (${issues.length}):`);
  for (const issue of [...new Set(issues)].slice(0, 40)) console.log(`- ${issue}`);
  process.exitCode = 1;
} else {
  console.log("no console/network issues");
}
