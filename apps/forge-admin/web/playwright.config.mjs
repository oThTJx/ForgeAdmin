/**
 * Playwright config for Forge Admin browser scripts (Task 32).
 * Scripts under `scripts/ui-*.mjs` use playwright-core directly; this file
 * documents ports, artifacts, and env for CI / local operators.
 */
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.dirname(fileURLToPath(import.meta.url));

/** @type {import('playwright').PlaywrightTestConfig} */
export default {
  testDir: path.join(root, "scripts"),
  timeout: 120_000,
  retries: 0,
  reporter: [["list"]],
  use: {
    baseURL: process.env.UI_BASE ?? "http://127.0.0.1:5180",
    viewport: { width: 1440, height: 900 },
    locale: "zh-CN",
    screenshot: "only-on-failure",
    trace: "off",
  },
  outputDir: path.resolve(root, "../../../.dev/shots-playwright"),
  // Not a Vitest suite — operators run ui-check / ui-golden-path via e2e-admin.
  testMatch: /ui-.*\.mjs$/,
};
