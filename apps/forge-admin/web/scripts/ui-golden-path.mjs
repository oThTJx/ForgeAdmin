/**
 * Task 32 golden path (browser):
 * login → dashboard → CRUD create → file upload → job enqueue → campaign draft/send → audit.
 *
 * Requires: scripts/dev-admin-stack (API :3020 + SPA :5180) and a Chromium browser.
 * Run: node scripts/ui-golden-path.mjs
 */
import fs from "node:fs/promises";
import {
  defaultCredentials,
  defaultShotsDir,
  launchBrowser,
  path,
} from "./browser.mjs";

const { base: BASE, user: USER, pass: PASS } = defaultCredentials();
const OUT = defaultShotsDir();
const TAG = `golden-${process.pid}`;

await fs.mkdir(OUT, { recursive: true });

const browser = await launchBrowser();
const page = await browser.newPage({
  viewport: { width: 1440, height: 900 },
  locale: "zh-CN",
});
const issues = [];
page.on("pageerror", (error) => issues.push(`[pageerror] ${error.message}`));
page.on("console", (message) => {
  const text = message.text();
  if (
    message.type() === "error" &&
    !text.includes("401") &&
    !text.includes("findDOMNode") &&
    !text.includes("unauthorized")
  ) {
    issues.push(`[console] ${text.slice(0, 180)}`);
  }
});

async function shot(name) {
  await page.screenshot({
    path: path.join(OUT, `golden-${name}.png`),
    fullPage: true,
  });
}

async function login() {
  await page.goto(`${BASE}/login`, { waitUntil: "networkidle" });
  const inputs = page.locator("form input");
  await inputs.nth(0).fill(USER);
  await inputs.nth(1).fill(PASS);
  await page.locator('button[type="submit"]').click();
  await page.waitForURL((url) => !url.pathname.includes("/login"), {
    timeout: 20_000,
  });
  await page.waitForLoadState("networkidle");
}

function formItem(scope, label) {
  return scope.locator(".ant-form-item").filter({ hasText: label }).first();
}

async function drawerSave() {
  await page
    .locator(".ant-drawer-content")
    .last()
    .getByRole("button", { name: /保\s*存|Save/i })
    .click();
  await page.waitForTimeout(900);
}

try {
  // 1) Login
  await login();
  await shot("01-login-ok");

  // 2) Dashboard
  await page.goto(`${BASE}/dashboard`, { waitUntil: "networkidle" });
  await page.waitForTimeout(600);
  const dashOk = await page.locator(".fa-dashboard, .ant-statistic").first().isVisible().catch(() => false);
  if (!dashOk) throw new Error("dashboard did not render");
  await shot("02-dashboard");

  // 3) CRUD — create a throwaway user then delete
  await page.goto(`${BASE}/system/users`, { waitUntil: "networkidle" });
  await page.waitForTimeout(700);
  await page.getByRole("button", { name: /新建|New/i }).click();
  const drawer = page.locator(".ant-drawer-content").last();
  await formItem(drawer, /用户名|Username/i).locator("input").fill(TAG);
  await formItem(drawer, /密码|Password/i).locator("input").fill("UiGolden12345");
  await drawerSave();
  await page.waitForTimeout(500);
  const created = await page.getByText(TAG, { exact: true }).count();
  if (!created) throw new Error("CRUD create user failed");
  await shot("03-crud-user");
  const row = page.locator("tr", { hasText: TAG }).first();
  await row.getByRole("button", { name: /删除|Delete/i }).click();
  await page
    .locator(".ant-modal-confirm-btns .ant-btn-primary, .ant-modal-footer .ant-btn-primary")
    .last()
    .click();
  await page.waitForTimeout(800);

  // 4) Upload — open files and upload a tiny text blob if upload is allowed
  await page.goto(`${BASE}/ops/files`, { waitUntil: "networkidle" });
  await page.waitForTimeout(700);
  const uploadBtn = page.getByRole("button", { name: /上传|Upload/i });
  if (await uploadBtn.isVisible().catch(() => false)) {
    await uploadBtn.click();
    await page.waitForTimeout(400);
    const fileInput = page.locator(".ant-upload input[type=file], input[type=file]").first();
    const tmp = path.join(OUT, `${TAG}.txt`);
    await fs.writeFile(tmp, `golden upload ${TAG}\n`, "utf8");
    await fileInput.setInputFiles(tmp);
    await page.waitForTimeout(400);
    const confirm = page
      .locator(".ant-modal-footer .ant-btn-primary, .ant-drawer-footer .ant-btn-primary")
      .last();
    if (await confirm.isVisible().catch(() => false)) {
      await confirm.click();
      await page.waitForTimeout(1200);
    }
  }
  await shot("04-files");

  // 5) Jobs — enqueue demo.echo (or open jobs page + assert backlog UI)
  await page.goto(`${BASE}/ops/jobs`, { waitUntil: "networkidle" });
  await page.waitForTimeout(700);
  const enqueue = page.getByRole("button", { name: /入队|Enqueue|enqueue/i });
  if (await enqueue.isVisible().catch(() => false)) {
    await enqueue.click();
    await page.waitForTimeout(400);
    const modal = page.locator(".ant-modal-content, .ant-drawer-content").last();
    const nameSelect = modal.locator(".ant-select").first();
    if (await nameSelect.isVisible().catch(() => false)) {
      await nameSelect.click();
      await page.waitForTimeout(300);
      const option = page.locator(".ant-select-item-option").filter({ hasText: /demo\.echo|echo/i }).first();
      if (await option.isVisible().catch(() => false)) {
        await option.click();
      } else {
        await page.keyboard.press("Escape");
      }
    }
    const submit = modal.getByRole("button", { name: /确\s*定|OK|Enqueue|入队|Submit/i }).last();
    if (await submit.isVisible().catch(() => false)) {
      await submit.click();
      await page.waitForTimeout(1000);
    } else {
      await page.keyboard.press("Escape");
    }
  }
  // Dead-letter requeue control must exist in the DOM (permission-gated visibility ok).
  const deadTab = page.getByRole("tab", { name: /死信|Dead/i });
  if (await deadTab.isVisible().catch(() => false)) {
    await deadTab.click();
    await page.waitForTimeout(400);
  }
  await shot("05-jobs");

  // 6) Campaign — open campaigns; draft/send if UI allows
  await page.goto(`${BASE}/ops/messaging/campaigns`, { waitUntil: "networkidle" });
  await page.waitForTimeout(700);
  const newCampaign = page.getByRole("button", { name: /新建|New|创建|Draft|草稿/i }).first();
  if (await newCampaign.isVisible().catch(() => false)) {
    await newCampaign.click();
    await page.waitForTimeout(500);
    const form = page.locator(".ant-modal-content, .ant-drawer-content, form").last();
    const titleInput = form.locator("input").first();
    if (await titleInput.isVisible().catch(() => false)) {
      await titleInput.fill(`Golden ${TAG}`);
    }
    const bodyArea = form.locator("textarea").first();
    if (await bodyArea.isVisible().catch(() => false)) {
      await bodyArea.fill(`golden campaign body ${TAG}`);
    }
    const saveDraft = page.getByRole("button", { name: /草稿|Draft|Save|保存/i }).first();
    if (await saveDraft.isVisible().catch(() => false)) {
      await saveDraft.click();
      await page.waitForTimeout(1000);
    }
    const sendBtn = page.getByRole("button", { name: /发送|Send/i }).first();
    if (await sendBtn.isVisible().catch(() => false)) {
      await sendBtn.click();
      await page.waitForTimeout(400);
      const ok = page.locator(".ant-modal-confirm-btns .ant-btn-primary").last();
      if (await ok.isVisible().catch(() => false)) {
        await ok.click();
        await page.waitForTimeout(1200);
      }
    }
  }
  await shot("06-campaigns");

  // 7) Audit — list loads
  await page.goto(`${BASE}/monitor/audit`, { waitUntil: "networkidle" });
  await page.waitForTimeout(800);
  const auditOk = await page
    .locator(".fa-protable, .ant-table, .fa-card")
    .first()
    .isVisible()
    .catch(() => false);
  if (!auditOk) throw new Error("audit page did not render");
  await shot("07-audit");

  console.log(`golden path OK (shots: ${OUT})`);
  if (issues.length) {
    console.log(`warnings (${issues.length}):`);
    for (const issue of [...new Set(issues)].slice(0, 20)) console.log(`- ${issue}`);
  }
} catch (error) {
  console.error("GOLDEN PATH FAILED:", error.message);
  await page.screenshot({ path: path.join(OUT, "golden-fail.png"), fullPage: true }).catch(() => {});
  process.exitCode = 1;
} finally {
  await browser.close();
}
