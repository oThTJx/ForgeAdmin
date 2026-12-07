/**
 * Regression check for the multi-tab rail's native horizontal scrolling.
 * Run against a logged-in-capable stack:
 *   node scripts/ui-tab-rail-scroll.mjs
 */
import { defaultCredentials, launchBrowser } from "./browser.mjs";

const { base, user, pass } = defaultCredentials();
const routes = [
  "/dashboard",
  "/system/users",
  "/system/roles",
  "/system/menus",
  "/system/depts",
  "/system/dicts",
  "/system/params",
  "/monitor/sessions",
  "/monitor/login-logs",
  "/monitor/audit",
  "/monitor/server",
  "/ops/jobs",
  "/ops/files",
  "/biz/orders",
  "/profile",
];

const browser = await launchBrowser();
const context = await browser.newContext({
  viewport: { width: 1440, height: 900 },
  locale: "zh-CN",
});
const page = await context.newPage();

try {
  await page.goto(`${base}/login`, { waitUntil: "networkidle" });
  const inputs = page.locator("form input");
  await inputs.nth(0).fill(user);
  await inputs.nth(1).fill(pass);
  await page.locator('button[type="submit"]').click();
  await page.waitForURL((url) => !url.pathname.includes("/login"), {
    timeout: 20_000,
  });

  for (const route of routes) {
    await page.goto(`${base}${route}`, { waitUntil: "networkidle" });
  }
  await page.waitForTimeout(300);

  const before = await page.evaluate(() => {
    const rail = document.querySelector(
      ".fa-multi-tabs .ant-tabs-nav-wrap, .fa-multi-tabs .fa-tab-rail",
    );
    const firstTab = document.querySelector(
      ".fa-multi-tabs .ant-tabs-tab, .fa-multi-tabs .fa-tab",
    );
    const activeTab = document.querySelector(
      ".fa-multi-tabs .ant-tabs-tab-active, .fa-multi-tabs .fa-tab.is-active",
    );
    const railRect = rail?.getBoundingClientRect();
    const firstRect = firstTab?.getBoundingClientRect();
    const activeRect = activeTab?.getBoundingClientRect();
    return {
      scrollLeft: rail?.scrollLeft ?? 0,
      maxScroll: rail ? rail.scrollWidth - rail.clientWidth : 0,
      railLeft: railRect?.left ?? 0,
      firstRight: firstRect?.right ?? 0,
      activeVisible:
        Boolean(railRect && activeRect) &&
        activeRect.right > railRect.left &&
        activeRect.left < railRect.right,
    };
  });

  if (before.scrollLeft <= 0 || before.maxScroll <= 0) {
    throw new Error(
      `tab rail did not overflow: ${JSON.stringify(before)}`,
    );
  }
  if (before.firstRight > before.railLeft || !before.activeVisible) {
    throw new Error(
      `unexpected initial rail position: ${JSON.stringify(before)}`,
    );
  }

  const target = page.locator(
    ".fa-multi-tabs .ant-tabs-tab, .fa-multi-tabs .fa-tab",
    { hasText: "在线会话" },
  );
  const targetBox = await target.boundingBox();
  if (!targetBox) throw new Error("visible target tab has no bounding box");
  await page.mouse.click(
    targetBox.x + targetBox.width / 2,
    targetBox.y + targetBox.height / 2,
  );
  await page.waitForTimeout(500);

  const after = await page.evaluate(() => {
    const rail = document.querySelector(
      ".fa-multi-tabs .ant-tabs-nav-wrap, .fa-multi-tabs .fa-tab-rail",
    );
    const firstTab = document.querySelector(
      ".fa-multi-tabs .ant-tabs-tab, .fa-multi-tabs .fa-tab",
    );
    const railRect = rail?.getBoundingClientRect();
    const firstRect = firstTab?.getBoundingClientRect();
    return {
      path: location.pathname,
      scrollLeft: rail?.scrollLeft ?? 0,
      firstRight: firstRect?.right ?? 0,
      railLeft: railRect?.left ?? 0,
    };
  });

  if (after.path !== "/monitor/sessions") {
    throw new Error(`clicked tab did not activate: ${JSON.stringify(after)}`);
  }
  if (after.scrollLeft <= 0 || after.firstRight > after.railLeft) {
    throw new Error(`tab rail jumped back to the start: ${JSON.stringify(after)}`);
  }

  if (process.env.UI_TAB_RAIL_SHOT) {
    await page.screenshot({ path: process.env.UI_TAB_RAIL_SHOT });
  }

  console.log(JSON.stringify({ ok: true, before, after }, null, 2));
} finally {
  await browser.close();
}
