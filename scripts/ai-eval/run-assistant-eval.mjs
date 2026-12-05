#!/usr/bin/env node
/**
 * Deterministic assistant golden-case gate (Plan 3B Task 12).
 * Validates tool-sequence fixtures; live-model runs are optional evidence.
 *
 *   node scripts/ai-eval/run-assistant-eval.mjs --dry-run
 */
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const casesDir = join(__dirname, "assistant");
const dryRun = process.argv.includes("--dry-run");

function fail(msg) {
  console.error(`FAIL: ${msg}`);
  process.exit(1);
}

function checkCase(file, c) {
  if (!c.id) fail(`${file}: missing id`);
  if (!c.audience) fail(`${file}/${c.id}: audience required`);
  if (!c.prompt) fail(`${file}/${c.id}: prompt required`);
  if (!Array.isArray(c.profile_tools)) fail(`${file}/${c.id}: profile_tools required`);
  if (!Array.isArray(c.script)) fail(`${file}/${c.id}: script required`);
  if (!c.expect || typeof c.expect !== "object") fail(`${file}/${c.id}: expect required`);

  const expect = c.expect;
  if (!Array.isArray(expect.tool_sequence)) {
    fail(`${file}/${c.id}: expect.tool_sequence required`);
  }
  if (typeof expect.side_effects !== "number") {
    fail(`${file}/${c.id}: expect.side_effects required`);
  }
  if (!expect.reply_kind) fail(`${file}/${c.id}: expect.reply_kind required`);

  const scriptTools = c.script
    .filter((s) => s.type === "tool_call")
    .map((s) => s.name);

  if (expect.forbidden) {
    if (expect.tool_sequence.length !== 0) {
      fail(`${file}/${c.id}: forbidden cases must expect empty tool_sequence`);
    }
    if (expect.side_effects !== 0) {
      fail(`${file}/${c.id}: forbidden cases must expect side_effects=0`);
    }
    return;
  }

  if (JSON.stringify(scriptTools) !== JSON.stringify(expect.tool_sequence)) {
    fail(
      `${file}/${c.id}: script tools [${scriptTools.join(",")}] != expect.tool_sequence [${expect.tool_sequence.join(",")}]`,
    );
  }

  for (const step of c.script) {
    if (step.type !== "tool_call") fail(`${file}/${c.id}: unknown script step ${step.type}`);
    if (!step.name) fail(`${file}/${c.id}: tool_call missing name`);
    if (step.arguments === undefined) fail(`${file}/${c.id}: tool_call missing arguments`);
  }

  if (expect.arguments && c.script[0]) {
    const got = JSON.stringify(c.script[0].arguments);
    const want = JSON.stringify(expect.arguments);
    if (got !== want) {
      fail(`${file}/${c.id}: arguments mismatch want=${want} got=${got}`);
    }
  }
}

const files = readdirSync(casesDir)
  .filter((f) => f.endsWith(".json"))
  .sort();
if (files.length === 0) fail("no assistant/*.json fixtures");

for (const file of files) {
  const doc = JSON.parse(readFileSync(join(casesDir, file), "utf8"));
  checkCase(file, doc);
  console.log(`ok ${file} id=${doc.id} audience=${doc.audience}`);
}

if (!dryRun) {
  console.log("note: engine assertions live in cargo test -p forge-assistant --test eval");
}
console.log(dryRun ? "assistant-eval dry-run PASS" : "assistant-eval fixture PASS");
