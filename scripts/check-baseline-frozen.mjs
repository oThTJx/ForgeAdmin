#!/usr/bin/env node
/**
 * Published-migration freeze gate (W8-4).
 *
 * `check-migrations.mjs` owns authoring rules and freezes the v1 baselines in
 * `scripts/migrations.lock.json`. This script is the standalone release gate:
 * every locked baseline must still hash to the recorded value, and a new
 * `0001_baseline.sql` that no lock entry covers is reported for review.
 * Numbered migrations are append-only by convention and are not frozen here.
 *
 * Usage:
 *   node scripts/check-baseline-frozen.mjs [--root <repo>]
 *   node scripts/check-baseline-frozen.mjs --update [--root <repo>]
 */
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const argv = process.argv.slice(2);
const rootArg = argv.indexOf("--root");
const ROOT =
  rootArg >= 0 && argv[rootArg + 1]
    ? argv[rootArg + 1]
    : join(dirname(fileURLToPath(import.meta.url)), "..");
const LOCK = join(ROOT, "scripts", "migrations.lock.json");
const SCAN_ROOTS = ["crates/modules", "apps/forge-admin/server/src"];
const MIGRATION_RE = /^\d{4}_[a-z0-9_]+\.sql$/;

function collectMigrationFiles() {
  const files = [];
  const walk = (dir) => {
    let entries;
    try {
      entries = readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      const path = join(dir, entry.name);
      if (entry.isDirectory()) {
        if (entry.name === "target" || entry.name === "node_modules") continue;
        walk(path);
      } else if (entry.name === "0001_baseline.sql") {
        files.push(path);
      } else if (MIGRATION_RE.test(entry.name) && dir.endsWith("migrations")) {
        files.push(path);
      }
    }
  };
  for (const root of SCAN_ROOTS) walk(join(ROOT, root));
  return files.sort();
}

function hash(path) {
  const text = readFileSync(path, "utf8").replaceAll("\r\n", "\n");
  return createHash("sha256").update(text).digest("hex");
}

const actual = Object.fromEntries(
  collectMigrationFiles().map((path) => [
    relative(ROOT, path).replaceAll("\\", "/"),
    hash(path),
  ]),
);

if (argv.includes("--update")) {
  mkdirSync(dirname(LOCK), { recursive: true });
  writeFileSync(
    LOCK,
    `${JSON.stringify({ frozen_at: new Date().toISOString(), baselines: actual }, null, 2)}\n`,
  );
  console.log(`baseline lock refreshed (${Object.keys(actual).length} files)`);
  process.exit(0);
}

if (!existsSync(LOCK)) {
  console.error(
    "baseline-frozen: scripts/migrations.lock.json is missing; run with --update after review",
  );
  process.exit(1);
}

const lock = JSON.parse(readFileSync(LOCK, "utf8")).baselines ?? {};
const violations = [];
for (const [file, expected] of Object.entries(lock)) {
  if (!actual[file]) {
    violations.push(`${file}: published migration is missing`);
  } else if (actual[file] !== expected) {
    violations.push(`${file}: published migration changed (add a new version instead)`);
  }
}
if (violations.length) {
  console.error("BASELINE-FROZEN violations:");
  for (const violation of violations) console.error(`  ${violation}`);
  process.exit(1);
}
const unlocked = Object.keys(actual).filter(
  (file) => file.endsWith("0001_baseline.sql") && !(file in lock),
);
if (unlocked.length) {
  console.log(
    `baseline-frozen: ${unlocked.length} migration(s) not locked yet (review, then --update): ${unlocked.join(", ")}`,
  );
}
console.log(`BASELINE-FROZEN OK (${Object.keys(lock).length} locked files).`);
