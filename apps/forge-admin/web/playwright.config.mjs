import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, devices } from "@playwright/test";

const root = path.dirname(fileURLToPath(import.meta.url));

/**
 * Browser smoke for the admin shell (single Playwright config).
 *
 * The suite runs against the Vite dev server and only exercises pages that do
 * not need a backend session: the login shell, its federated entry and the
 * unknown-route fallback. `scripts/ui-*.mjs` are operator scripts driven by
 * `node`, not Playwright specs, so `e2e/` is the only browser suite.
 */
export default defineConfig({
  testDir: path.join(root, "e2e"),
  timeout: 30_000,
  expect: { timeout: 10_000 },
  fullyParallel: false,
  retries: 0,
  reporter: [["list"]],
  use: {
    baseURL: process.env.UI_BASE ?? "http://127.0.0.1:5180",
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
    locale: "zh-CN",
  },
  projects: [
    {
      name: "chromium",
      use: {
        ...devices["Desktop Chrome"],
        // Use an already-installed browser when the runner's pinned revision is
        // absent (offline/CI cache); Playwright otherwise downloads one.
        launchOptions: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
          ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
          : {},
      },
    },
  ],
  webServer: {
    command: "pnpm exec vite --port 5180 --strictPort",
    url: "http://127.0.0.1:5180",
    reuseExistingServer: true,
    timeout: 120_000,
  },
});