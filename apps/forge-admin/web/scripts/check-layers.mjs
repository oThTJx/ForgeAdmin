#!/usr/bin/env node
/**
 * Layer gate with a baseline.
 *
 * Rules live in `.dependency-cruiser.cjs` and are `warn`, so the cruise itself
 * always exits 0. This script turns the violation counts into a ratchet: a rule
 * may keep its count or lose violations, never gain them.
 *
 *   node scripts/check-layers.mjs                 # compare against the baseline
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
  const stdout = execFileSync(process.execPath, args, {
    cwd: WEB_ROOT,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  return JSON.parse(stdout);
}

const report = cruise();
const counts = {};
for (const violation of report.summary?.violations ?? []) {
  const rule = violation.rule?.name ?? "unknown";
  counts[rule] = (counts[rule] ?? 0) + 1;
}

if (process.argv.includes("--write-baseline")) {
  const payload = {
    generatedAt: new Date().toISOString().slice(0, 10),
    note: "Warn-mode baseline. A rule may only go down. Task 30 turns the rules into errors.",
    total: Object.values(counts).reduce((a, b) => a + b, 0),
    rules: counts,
  };
  fs.mkdirSync(path.dirname(BASELINE), { recursive: true });
  fs.writeFileSync(BASELINE, `${JSON.stringify(payload, null, 2)}\n`, "utf8");
  console.log(`wrote ${path.relative(process.cwd(), BASELINE)}`);
  console.log(`  total ${payload.total}`);
  for (const [rule, count] of Object.entries(counts).sort((a, b) => b[1] - a[1])) {
    console.log(`  ${rule.padEnd(28)} ${count}`);
  }
  process.exit(0);
}

if (!fs.existsSync(BASELINE)) {
  console.error(`missing baseline: ${BASELINE}\nrun with --write-baseline first`);
  process.exit(2);
}

const baseline = JSON.parse(fs.readFileSync(BASELINE, "utf8")).rules ?? {};
const regressions = [];
const rules = new Set([...Object.keys(baseline), ...Object.keys(counts)]);

for (const rule of [...rules].sort()) {
  const now = counts[rule] ?? 0;
  const allowed = baseline[rule] ?? 0;
  if (now > allowed) {
    regressions.push(`${rule} ${allowed} → ${now}`);
    console.log(`✗ ${rule.padEnd(28)} ${now} (baseline ${allowed})`);
  } else {
    console.log(`${now < allowed ? "↓" : " "} ${rule.padEnd(28)} ${now} (baseline ${allowed})`);
  }
}

if (regressions.length) {
  console.error(`\n${regressions.length} layer rule(s) regressed:`);
  for (const line of regressions) console.error(`  ${line}`);
  process.exit(1);
}

console.log("\nLAYERS OK.");