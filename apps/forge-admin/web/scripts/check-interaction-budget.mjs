#!/usr/bin/env node
/**
 * Interaction budget gate (R9).
 *
 * Runs the vitest suites that encode the budgets:
 *   - tab switch re-render ≤ 2
 *   - search 10 chars → ≤ 2 deferred filter commits / filterMenuTree calls
 *   - refresh single Tab → invalidateQueries({ type: "active" }) only
 *   - assistant first keystroke < 100ms (+ composer isolation)
 *
 *   node scripts/check-interaction-budget.mjs
 *   pnpm run check:interaction
 */
import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WEB_ROOT = path.resolve(HERE, "..");

const SUITES = [
  "tests/perf/interaction-budget.test.tsx",
  "tests/modules/menu-search-deferred.test.tsx",
  "tests/modules/permission-search-deferred.test.tsx",
  "tests/modules/assistant-composer-isolation.test.tsx",
  "tests/runtime/query-cache-scope.test.ts",
];

const result = spawnSync(
  // Calling pnpm here made the gate depend on the toolchain version: this repo
  // pins a different pnpm than corepack resolves, so the wrapper refused to run
  // and the budget could not be checked locally at all.
  path.join(
    WEB_ROOT,
    "node_modules",
    ".bin",
    process.platform === "win32" ? "vitest.cmd" : "vitest",
  ),
  ["run", ...SUITES],
  {
    cwd: WEB_ROOT,
    stdio: "inherit",
    shell: process.platform === "win32",
    env: process.env,
  },
);

if (result.error) {
  console.error(result.error);
  process.exit(1);
}

process.exit(result.status === null ? 1 : result.status);
