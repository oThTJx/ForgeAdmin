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

const FALLBACK_ROUTES = [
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
  ["members", "/member/users"],
  ["messaging-inbox", "/ops/messaging/inbox"],
  ["messaging-campaigns", "/ops/messaging/campaigns"],
  ["jobs", "/ops/jobs"],
  ["files", "/ops/files"],
  ["infra-mail", "/system/infra/mail"],
  ["infra-sms", "/system/infra/sms"],
  ["infra-storage", "/system/infra/storage"],
  ["infra-channels", "/system/infra/channels"],
  ["infra-payment", "/system/infra/payment"],
  ["ai-providers", "/system/infra/ai/providers"],
  ["ai-models", "/system/infra/ai/models"],
  ["ai-routing", "/system/infra/ai/routing"],
  ["orders", "/biz/orders"],
  ["crm-customers", "/biz/crm/customers"],
  ["crm-contacts", "/biz/crm/contacts"],
  ["crm-opportunities", "/biz/crm/opportunities"],
  ["crm-activities", "/biz/crm/activities"],
  ["crm-products", "/biz/crm/products"],
  ["profile", "/profile"],
];

function routeName(path) {
  return path.replace(/^\//, "").replace(/[^a-z0-9-]+/gi, "-");
}

async function discoverRoutes(page) {
  return page.evaluate(async () => {
    const response = await fetch("/api/admin/menus/tree", { credentials: "include" });
    if (!response.ok) throw new Error(`menu discovery failed: ${response.status}`);
    const body = await response.json();
    const roots = Array.isArray(body) ? body : (body.data ?? []);
    const paths = [];
    const walk = (nodes) => {
      for (const node of nodes) {
        if (node.menu_type === "menu" && node.path && node.component_key) {
          paths.push(node.path);
        }
        if (node.children?.length) walk(node.children);
      }
    };
    walk(roots);
    return paths;
  });
}

function mergeRoutes(discovered) {
  const labels = new Map(FALLBACK_ROUTES.map(([name, route]) => [route, name]));
  const routes = new Map(FALLBACK_ROUTES);
  for (const route of discovered) {
    if (!routes.has(route)) routes.set(routeName(route), route);
  }
  return [...routes].map(([name, route]) => [labels.get(route) ?? name, route]);
}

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
const loginLayout = await page.evaluate(() => {
  const rect = (selector) => {
    const element = document.querySelector(selector);
    if (!element) return null;
    const box = element.getBoundingClientRect();
    return { x: box.x, y: box.y, width: box.width, height: box.height };
  };
  return {
    viewport: { width: window.innerWidth, height: window.innerHeight },
    root: rect(".fa-login"),
    brand: rect(".fa-login-brand"),
    panel: rect(".fa-login-panel"),
  };
});
const { viewport, root, brand, panel } = loginLayout;
if (
  !root ||
  !brand ||
  !panel ||
  Math.abs(root.width - viewport.width) > 1 ||
  Math.abs(root.height - viewport.height) > 1 ||
  Math.abs(brand.y - panel.y) > 1 ||
  Math.abs(brand.height - panel.height) > 1
) {
  issues.push(
    `[layout] login columns must share the full viewport row: ${JSON.stringify(loginLayout)}`,
  );
}
await page.screenshot({ path: path.join(OUT, "login.png"), fullPage: true });

const inputs = page.locator("form input");
await inputs.nth(0).fill(USER);
await inputs.nth(1).fill(PASS);
await page.locator('button[type="submit"]').click();
await page.waitForURL((url) => !url.pathname.includes("/login"), { timeout: 20000 });
await page.waitForLoadState("networkidle");

const routes = mergeRoutes(await discoverRoutes(page));
for (const [name, route] of routes) {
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
await page.goto(`${BASE}/system/users`, { waitUntil: "networkidle" });
await page.waitForTimeout(900);
await page.screenshot({ path: path.join(OUT, "users-dark.png"), fullPage: true });

const primaryContrast = await page
  .locator(".ant-btn-primary")
  .first()
  .evaluate((element) => {
    const parse = (value) => value.match(/\d+/g)?.slice(0, 3).map(Number) ?? [];
    const linear = (channel) => {
      const value = channel / 255;
      return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
    };
    const luminance = (rgb) =>
      0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2]);
    const style = getComputedStyle(element);
    const foreground = luminance(parse(style.color));
    const background = luminance(parse(style.backgroundColor));
    return (Math.max(foreground, background) + 0.05) /
      (Math.min(foreground, background) + 0.05);
  })
  .catch(() => null);
if (primaryContrast !== null && primaryContrast < 4.5) {
  issues.push(`[contrast] dark primary button is ${primaryContrast.toFixed(2)}:1`);
}
await page.evaluate(() => localStorage.removeItem("forge_theme"));

// Mobile login and operational screen snapshots.
const mobile = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: "zh-CN" });
const mobilePage = await mobile.newPage();
await mobilePage.goto(`${BASE}/login`, { waitUntil: "networkidle" });
await mobilePage.screenshot({ path: path.join(OUT, "login-mobile.png"), fullPage: true });
const mobileInputs = mobilePage.locator("form input");
await mobileInputs.nth(0).fill(USER);
await mobileInputs.nth(1).fill(PASS);
await mobilePage.locator('button[type="submit"]').click();
await mobilePage.waitForURL((url) => !url.pathname.includes("/login"), { timeout: 20000 });
await mobilePage.goto(`${BASE}/system/users`, { waitUntil: "networkidle" });
await mobilePage.waitForTimeout(900);
await mobilePage.screenshot({ path: path.join(OUT, "users-mobile.png"), fullPage: true });

await browser.close();

console.log(`shots: ${OUT}`);
if (issues.length) {
  console.log(`issues (${issues.length}):`);
  for (const issue of [...new Set(issues)].slice(0, 40)) console.log(`- ${issue}`);
  process.exitCode = 1;
} else {
  console.log("no console/network issues");
}
