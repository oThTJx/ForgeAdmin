/**
 * Cached tabs must own their scroll position. Switching between two long-list
 * tabs must restore the scroll offset that belonged to each tab.
 */
import { defaultCredentials, launchBrowser } from "./browser.mjs";

const { base, user, pass } = defaultCredentials();
const browser = await launchBrowser();
const context = await browser.newContext({
  viewport: { width: 1138, height: 900 },
  locale: "zh-CN",
});
const page = await context.newPage();

const activeScroller = () =>
  page.evaluate(() => {
    const main = document.querySelector("#forge-main-content");
    const pane = document.querySelector(".fa-tab-pane.is-current");
    const scroller =
      pane && pane.scrollHeight > pane.clientHeight + 2 ? pane : main;
    return {
      path: location.pathname,
      mainScrollTop: main?.scrollTop ?? null,
      paneScrollTop: pane?.scrollTop ?? null,
      scrollerScrollTop: scroller?.scrollTop ?? null,
      scrollerClientHeight: scroller?.clientHeight ?? null,
      scrollerScrollHeight: scroller?.scrollHeight ?? null,
    };
  });

const scrollActive = (top) =>
  page.evaluate((top) => {
    const main = document.querySelector("#forge-main-content");
    const pane = document.querySelector(".fa-tab-pane.is-current");
    const scroller =
      pane && pane.scrollHeight > pane.clientHeight + 2 ? pane : main;
    scroller.scrollTo({ top, left: 0, behavior: "auto" });
    return {
      top: scroller.scrollTop,
      clientHeight: scroller.clientHeight,
      scrollHeight: scroller.scrollHeight,
    };
  }, top);

const waitForActive = (path) =>
  page.waitForFunction(
    (expected) =>
      document
        .querySelector(".fa-tab-pane.is-current")
        ?.getAttribute("data-tab-path") === expected,
    path,
    { timeout: 10_000 },
  );

try {
  await page.goto(`${base}/login`, { waitUntil: "networkidle" });
  const inputs = page.locator("form input");
  await inputs.nth(0).fill(user);
  await inputs.nth(1).fill(pass);
  await page.locator('button[type="submit"]').click();
  await page.waitForURL((url) => !url.pathname.includes("/login"), {
    timeout: 20_000,
  });

  await page.goto(`${base}/dashboard`, { waitUntil: "networkidle" });
  await page.waitForTimeout(300);
  await page
    .getByRole("complementary")
    .getByText("监控", { exact: true })
    .click();
  await page.waitForTimeout(150);
  await page.locator('a[href="/monitor/sessions"]').first().click();
  await page.waitForTimeout(800);
  await page.waitForTimeout(150);
  await page.locator('a[href="/monitor/login-logs"]').first().click();
  await page.waitForTimeout(800);

  await page
    .locator(".fa-multi-tabs .fa-tab", { hasText: "在线会话" })
    .locator(".fa-tab-main")
    .click();
  await waitForActive("/monitor/sessions");
  const sessionsScrolled = await scrollActive(240);
  await page.waitForTimeout(100);
  const sessionsBefore = await activeScroller();

  await page
    .locator(".fa-multi-tabs .fa-tab", { hasText: "登录日志" })
    .locator(".fa-tab-main")
    .click();
  await waitForActive("/monitor/login-logs");
  const loginScrolled = await scrollActive(360);
  await page.waitForTimeout(100);
  const loginBefore = await activeScroller();

  await page
    .locator(".fa-multi-tabs .fa-tab", { hasText: "在线会话" })
    .locator(".fa-tab-main")
    .click();
  await waitForActive("/monitor/sessions");
  const sessionsAfter = await activeScroller();

  await page
    .locator(".fa-multi-tabs .fa-tab", { hasText: "登录日志" })
    .locator(".fa-tab-main")
    .click();
  await waitForActive("/monitor/login-logs");
  const loginAfter = await activeScroller();

  if (sessionsScrolled.top < 200 || loginScrolled.top < 300) {
    throw new Error(
      `test pages did not produce enough scroll range: ${JSON.stringify({
        sessionsScrolled,
        loginScrolled,
      })}`,
    );
  }
  if (
    Math.abs(sessionsAfter.scrollerScrollTop - sessionsBefore.scrollerScrollTop) >
    2
  ) {
    throw new Error(
      `sessions scroll position changed: ${JSON.stringify({
        sessionsBefore,
        sessionsAfter,
      })}`,
    );
  }
  if (
    Math.abs(loginAfter.scrollerScrollTop - loginBefore.scrollerScrollTop) > 2
  ) {
    throw new Error(
      `login-log scroll position changed: ${JSON.stringify({
        loginBefore,
        loginAfter,
      })}`,
    );
  }

  console.log(
    JSON.stringify(
      {
        ok: true,
        sessionsBefore,
        loginBefore,
        sessionsAfter,
        loginAfter,
      },
      null,
      2,
    ),
  );
} finally {
  await browser.close();
}
