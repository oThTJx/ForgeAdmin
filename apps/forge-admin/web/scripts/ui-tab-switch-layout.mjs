/**
 * Regression check for cached-tab switching:
 * - no horizontal overflow on the page body
 * - no transient Ant Table height jump while a hidden pane is restored
 * - the table wrapper fills the data card body
 */
import { defaultCredentials, launchBrowser } from "./browser.mjs";

const { base, user, pass } = defaultCredentials();
const browser = await launchBrowser();
const context = await browser.newContext({
  viewport: { width: 1138, height: 900 },
  locale: "zh-CN",
});
const page = await context.newPage();
const pageErrors = [];
page.on("pageerror", (error) => pageErrors.push(error.message));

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
  await page.waitForTimeout(400);
  await page.getByText("业务运营", { exact: true }).click();
  await page.waitForTimeout(150);
  await page.getByText("会员", { exact: true }).click();
  await page.waitForTimeout(150);
  await page.locator('a[href="/member/users"]').first().click();
  await page.waitForTimeout(800);

  await page.getByText("监控", { exact: true }).click();
  await page.waitForTimeout(200);
  await page.locator('a[href="/monitor/audit"]').first().click();
  await page.waitForTimeout(800);

  const hiddenPanes = await page.evaluate(() => {
    const panes = [...document.querySelectorAll(".fa-tab-pane")].filter(
      (pane) => {
        const style = getComputedStyle(pane);
        return style.display === "none" || pane.getClientRects().length === 0;
      },
    );
    return {
      count: panes.length,
      painters: panes.flatMap((pane) =>
        [...pane.querySelectorAll("*")].flatMap((node) => {
          const style = getComputedStyle(node);
          const rect = node.getBoundingClientRect();
          return style.display !== "none" &&
            style.visibility === "visible" &&
            rect.width > 0 &&
            rect.height > 0
            ? [
                {
                  pane: pane.getAttribute("data-tab-path"),
                  tag: node.tagName,
                  className:
                    typeof node.className === "string" ? node.className : "",
                },
              ]
            : [];
        }),
      ),
    };
  });
  if (hiddenPanes.count === 0) {
    throw new Error("cached pane was not retained as a hidden tab");
  }
  if (hiddenPanes.painters.length > 0) {
    throw new Error(
      `hidden tab still paints descendants: ${JSON.stringify(hiddenPanes.painters)}`,
    );
  }

  await page.evaluate(() => {
    const main = document.querySelector("#forge-main-content");
    window.__tabSwitchLayoutSamples = [];
    const started = performance.now();
    const tick = (now) => {
      const pane = document.querySelector(".fa-tab-pane.is-current");
      const visiblePanes = [
        ...document.querySelectorAll(".fa-tab-pane[data-tab-path]"),
      ]
        .filter((node) => {
          const style = getComputedStyle(node);
          return (
            !node.hasAttribute("hidden") &&
            style.display !== "none" &&
            style.visibility === "visible"
          );
        })
        .map((node) => node.getAttribute("data-tab-path"));
      const cardBody = pane?.querySelector(".fa-data-card > .ant-pro-card-body");
      const toolbar = pane?.querySelector(".ant-pro-table-list-toolbar");
      const wrapper = pane?.querySelector(".ant-table-wrapper");
      const style = main ? getComputedStyle(main) : null;
      window.__tabSwitchLayoutSamples.push({
        at: Math.round(now - started),
        path: location.pathname,
        visiblePanes,
        overflowX: style?.overflowX ?? null,
        mainClientWidth: main?.clientWidth ?? null,
        mainScrollWidth: main?.scrollWidth ?? null,
        cardBodyHeight: cardBody?.getBoundingClientRect().height ?? null,
        cardBodyTop: cardBody?.getBoundingClientRect().top ?? null,
        cardBodyBottom: cardBody?.getBoundingClientRect().bottom ?? null,
        toolbarHeight: toolbar?.getBoundingClientRect().height ?? 0,
        toolbarBottom: toolbar?.getBoundingClientRect().bottom ?? null,
        wrapperTop: wrapper?.getBoundingClientRect().top ?? null,
        wrapperBottom: wrapper?.getBoundingClientRect().bottom ?? null,
        wrapperHeight: wrapper?.getBoundingClientRect().height ?? null,
      });
      if (now - started < 400) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  await page.evaluate(() => {
    const original = document.startViewTransition?.bind(document);
    window.__tabViewTransitions = 0;
    if (!original) {
      throw new Error("View Transition API is unavailable");
    }
    document.startViewTransition = (update) => {
      window.__tabViewTransitions += 1;
      return original(update);
    };
  });

  await page
    .locator(".fa-multi-tabs .fa-tab", { hasText: "会员用户" })
    .locator(".fa-tab-main")
    .click();
  await page.waitForTimeout(500);

  const samples = await page.evaluate(() => window.__tabSwitchLayoutSamples);
  const viewTransitions = await page.evaluate(
    () => window.__tabViewTransitions,
  );
  const active = samples.filter(
    (sample) =>
      sample.path === "/member/users" &&
      sample.cardBodyHeight != null &&
      sample.wrapperHeight != null,
  );
  if (!active.length) {
    throw new Error(`no active-pane layout samples: ${JSON.stringify(samples)}`);
  }

  const final = active.at(-1);
  const wrapperHeights = active.map((sample) => sample.wrapperHeight);
  const wrapperDelta = Math.max(...wrapperHeights) - Math.min(...wrapperHeights);
  const overflowFrames = active.filter(
    (sample) =>
      sample.mainClientWidth != null &&
      sample.mainScrollWidth != null &&
      sample.mainScrollWidth > sample.mainClientWidth,
  ).length;
  const blankFrames = active.filter(
    (sample) => sample.visiblePanes.length === 0,
  );

  if (!["clip", "hidden"].includes(final.overflowX)) {
    throw new Error(`page body still owns horizontal overflow: ${final.overflowX}`);
  }
  if (overflowFrames > 0) {
    throw new Error(`main content overflowed in ${overflowFrames} frame(s)`);
  }
  if (blankFrames.length > 0) {
    throw new Error(
      `tab switch had ${blankFrames.length} frame(s) without a visible pane`,
    );
  }
  if (viewTransitions > 0) {
    throw new Error(
      `tab switch must not snapshot the full shell with View Transition (${viewTransitions} call(s))`,
    );
  }
  if (pageErrors.length > 0) {
    throw new Error(`tab switch raised page errors: ${JSON.stringify(pageErrors)}`);
  }
  if (wrapperDelta > 2) {
    throw new Error(`table wrapper jumped by ${wrapperDelta}px during switch`);
  }
  if (Math.abs(final.wrapperTop - final.toolbarBottom) > 2) {
    throw new Error(
      `table wrapper does not follow the toolbar: ${JSON.stringify(final)}`,
    );
  }
  if (final.cardBodyBottom - final.wrapperBottom > 20) {
    throw new Error(
      `table wrapper does not fill card body: ${JSON.stringify(final)}`,
    );
  }

  await page.goto(`${base}/monitor/sessions`, { waitUntil: "networkidle" });
  await page.waitForTimeout(800);
  const longList = await page.evaluate(() => {
    const main = document.querySelector("#forge-main-content");
    const pane = document.querySelector(".fa-tab-pane.is-current");
    const content = pane?.querySelector(".ant-table-content");
    const rows = pane?.querySelectorAll(".ant-table-tbody > tr");
    const lastRow = rows?.item((rows?.length ?? 0) - 1);
    return {
      mainClientHeight: main?.clientHeight ?? null,
      mainScrollHeight: main?.scrollHeight ?? null,
      contentClientHeight: content?.clientHeight ?? null,
      contentScrollHeight: content?.scrollHeight ?? null,
      contentOverflowY: content ? getComputedStyle(content).overflowY : null,
      lastRowBottom: lastRow?.getBoundingClientRect().bottom ?? null,
      contentBottom: content?.getBoundingClientRect().bottom ?? null,
      rowCount: rows?.length ?? 0,
    };
  });
  if (
    longList.lastRowBottom != null &&
    longList.contentBottom != null &&
    longList.lastRowBottom > longList.contentBottom + 2 &&
    longList.contentOverflowY === "hidden"
  ) {
    throw new Error(`long table rows are clipped: ${JSON.stringify(longList)}`);
  }

  if (process.env.UI_TAB_LAYOUT_SHOT) {
    await page.screenshot({ path: process.env.UI_TAB_LAYOUT_SHOT });
  }

  console.log(
    JSON.stringify(
      {
        ok: true,
        final,
        wrapperMin: Math.min(...wrapperHeights),
        wrapperMax: Math.max(...wrapperHeights),
        frames: active.length,
        longList,
      },
      null,
      2,
    ),
  );
} finally {
  await browser.close();
}
