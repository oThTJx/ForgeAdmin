#!/usr/bin/env node
/**
 * Deterministic agent-run eval gate (Plan 5 Task 8).
 * Validates golden case-analysis fixtures (tool/step sequence, not model prose).
 *
 *   node scripts/agent-eval/run-agent-eval.mjs --dry-run
 */
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const casesDir = join(__dirname, "case-analysis");
const dryRun = process.argv.includes("--dry-run");

function fail(msg) {
  console.error(`FAIL: ${msg}`);
  process.exit(1);
}

const files = readdirSync(casesDir)
  .filter((f) => f.endsWith(".json"))
  .sort();
if (files.length === 0) fail("no case-analysis/*.json fixtures");

for (const file of files) {
  const doc = JSON.parse(readFileSync(join(casesDir, file), "utf8"));
  if (!doc.id) fail(`${file}: id required`);
  if (!doc.kind) fail(`${file}: kind required`);
  if (!Array.isArray(doc.steps) || doc.steps.length === 0) fail(`${file}: steps required`);
  if (!doc.expect?.pause_at) fail(`${file}: expect.pause_at required`);
  if (!Array.isArray(doc.expect.draft_citations)) fail(`${file}: draft_citations required`);
  for (const c of doc.expect.draft_citations) {
    if (!c.path || !c.version) fail(`${file}: citation needs path+version`);
  }
  console.log(`ok ${file} id=${doc.id} steps=${doc.steps.length}`);
}

console.log(dryRun ? "agent-eval dry-run PASS" : "agent-eval fixture PASS");
