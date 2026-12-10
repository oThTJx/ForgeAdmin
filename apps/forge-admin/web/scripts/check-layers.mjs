#!/usr/bin/env node
/**
 * Layer gate (error mode).
 *
 * Rules live in `.dependency-cruiser.cjs` as `error`. This script fails on any
 * violation. `--write-baseline` still records the current counts for history.
 *
 *   node scripts/check-layers.mjs
 *   node scripts/check-layers.mjs --write-baseline
 */
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WEB_ROOT = path.resolve(HERE, "..");
const BASELINE = path.resolve(
  WEB_ROOT,
  "../../../docs/superpowers/baselines/2026-12-10-frontend-depcruise-baseline.json",
);

function depcruiseBinary() {
  const pkgPath = path.join(WEB_ROOT, "node_modules/dependency-cruiser/package.json");
  const pkg = JSON.parse(fs.readFileSync(pkgPath, "utf8"));
  const bin = typeof pkg.bin === "string" ? pkg.bin : pkg.bin?.depcruise;
  if (!bin) throw new Error("cannot locate the dependency-cruiser binary");
  return path.join(WEB_ROOT, "node_modules/dependency-cruiser", bin);
}

function cruise() {
  const args = [
    depcruiseBinary(),
    "src",
    "--config",
    ".dependency-cruiser.cjs",
    "--output-type",
    "json",
  ];
  try {
    const stdout = execFileSync(process.execPath, args, {
      cwd: WEB_ROOT,
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    });
    return JSON.parse(stdout);
  } catch (err) {
    // Error-mode depcruise exits non-zero when violations exist; JSON is still on stdout.
    if (typeof err.stdout === "string" && err.stdout.trim()) {
      return JSON.parse(err.stdout);
    }
    throw err;
  }
}

const report = cruise();
const counts = {};
for (const violation of report.summary?.violations ?? []) {
  const rule = violation.rule?.name ?? "unknown";
  counts[rule] = (counts[rule] ?? 0) + 1;
}
const total = Object.values(counts).reduce((a, b) => a + b, 0);

if (process.argv.includes("--write-baseline")) {
  const payload = {
    generatedAt: new Date().toISOString().slice(0, 10),
    note: "Error-mode wall. Any violation fails the gate; counts must stay at 0.",
    total,
    rules: counts,
  };
  fs.mkdirSync(path.dirname(BASELINE), { recursive: true });
  fs.writeFileSync(BASELINE, `${JSON.stringify(payload, null, 2)}\n`, "utf8");
  console.log(`wrote ${path.relative(process.cwd(), BASELINE)}`);
  console.log(`  total ${payload.total}`);
  for (const [rule, count] of Object.entries(counts).sort((a, b) => b[1] - a[1])) {
    console.log(`  ${rule.padEnd(28)} ${count}`);
  }
  process.exit(total === 0 ? 0 : 1);
}

if (total > 0) {
  console.error(`${total} layer violation(s):`);
  for (const [rule, count] of Object.entries(counts).sort((a, b) => b[1] - a[1])) {
    console.error(`  ${rule.padEnd(28)} ${count}`);
  }
  for (const violation of report.summary?.violations ?? []) {
    const from = violation.from ?? "?";
    const to = violation.to ?? "?";
    console.error(`  - [${violation.rule?.name}] ${from} → ${to}`);
  }
  process.exit(1);
}

console.log("LAYERS OK.");
