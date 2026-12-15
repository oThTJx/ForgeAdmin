#!/usr/bin/env node
/**
 * Migration authoring gate (ADR-033).
 *
 * Rules:
 *  - New migrations live in `<owner>/src/migrations/NNNN_snake_name.sql`
 *    (v1 baselines keep their existing file until the freeze).
 *  - Versions are unique per owner (file name prefix).
 *  - Destructive DDL (DROP/TRUNCATE/RENAME/type change/DELETE) must carry a
 *    `-- contract:` annotation in the first 10 lines.
 */
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, statSync, writeFileSync, existsSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const SCAN_ROOTS = ["crates/modules", "apps/forge-admin/server/src"];
const FILE_RE = /^(\d{4})_[a-z0-9_]+\.sql$/;
const DESTRUCTIVE = [
  /\bDROP\s+(TABLE|COLUMN)\b/i,
  /\bALTER\s+TABLE\b[\s\S]*?\bDROP\b/i,
  /\bALTER\s+COLUMN\b[\s\S]*?\bTYPE\b/i,
  /\bRENAME\s+(COLUMN|TO)\b/i,
  /\bTRUNCATE\b/i,
  /\bDELETE\s+FROM\b/i,
];
const CONTRACT = /--\s*contract:\s*\S/i;
const LOCK_PATH = join(ROOT, "scripts", "migrations.lock.json");
const UPDATE_LOCK = process.argv.includes("--update-lock");
const baselines = [];

const violations = [];
const seen = new Map(); // owner dir -> Set(version)

function walk(dir) {
  let entries;
  try {
    entries = readdirSync(dir);
  } catch {
    return;
  }
  for (const entry of entries) {
    const path = join(dir, entry);
    const stat = statSync(path);
    if (stat.isDirectory()) {
      if (entry === "target" || entry === "node_modules") continue;
      walk(path);
    } else if (entry.endsWith(".sql") && dir.endsWith("migrations")) {
      if (entry === "0001_baseline.sql") baselines.push(path);
      else checkMigration(dir, path);
    }
  }
}

function checkMigration(dir, path) {
  const file = basename(path);
  const match = FILE_RE.exec(file);
  if (!match) {
    violations.push(`${path}: file name must match NNNN_snake_name.sql`);
    return;
  }
  const version = Number(match[1]);
  if (!seen.has(dir)) seen.set(dir, new Set());
  if (seen.get(dir).has(version)) {
    violations.push(`${path}: duplicate migration version ${version} in ${dir}`);
  }
  seen.get(dir).add(version);

  const sql = readFileSync(path, "utf8");
  const head = sql.split(/\r?\n/).slice(0, 10).join("\n");
  if (CONTRACT.test(head)) return;
  for (const pattern of DESTRUCTIVE) {
    if (pattern.test(sql)) {
      violations.push(
        `${path}: destructive DDL requires a \`-- contract: <reason>\` annotation in the first 10 lines`,
      );
      return;
    }
  }
}

for (const root of SCAN_ROOTS) walk(join(ROOT, root));

// v1 baselines freeze at the first production release: once the lock file
// exists, edited baselines fail until the lock is intentionally refreshed.
const hashes = {};
for (const path of baselines.sort()) {
  const key = path.slice(ROOT.length + 1).replaceAll("\\", "/");
  // Hash the normalized (LF) text so CRLF working-tree checkouts do not drift.
  const text = readFileSync(path, "utf8").replaceAll("\r\n", "\n");
  hashes[key] = createHash("sha256").update(text).digest("hex");
}
if (UPDATE_LOCK) {
  writeFileSync(LOCK_PATH, `${JSON.stringify({ frozen_at: new Date().toISOString(), baselines: hashes }, null, 2)}
`);
  console.log(`baseline lock refreshed (${Object.keys(hashes).length} files)`);
} else if (existsSync(LOCK_PATH)) {
  const lock = JSON.parse(readFileSync(LOCK_PATH, "utf8")).baselines ?? {};
  for (const [key, hash] of Object.entries(lock)) {
    if (!hashes[key]) violations.push(`${key}: locked baseline is missing`);
    else if (hashes[key] !== hash) {
      violations.push(`${key}: frozen baseline changed (use a new migration version)`);
    }
  }
}

if (violations.length) {
  console.error("MIGRATION violations:");
  for (const violation of violations) console.error(`  ${violation}`);
  process.exit(1);
}
console.log("MIGRATIONS OK.");
