#!/usr/bin/env node
/**
 * Deterministic model-eval gate.
 * --dry-run validates fixtures without calling a live model.
 * Cases bind to RouteKey (not removed Purpose).
 */
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const dryRun = process.argv.includes("--dry-run");

function fail(msg) {
  console.error(`FAIL: ${msg}`);
  process.exit(1);
}

function assertRouteKey(raw, where) {
  if (!raw || typeof raw !== "string") fail(`${where}: route required`);
  const parts = raw.split(".");
  if (parts.length < 2) fail(`${where}: route needs >=2 segments`);
  for (const part of parts) {
    if (!part || !/^[a-z][a-z0-9_]*$/.test(part)) {
      fail(`${where}: invalid route ${raw}`);
    }
  }
}

function checkCase(file, c) {
  if (!c.id) fail(`${file}: case missing id`);
  if (!c.expect_tool) fail(`${file}/${c.id}: expect_tool required`);
  const resp = c.fixture_response;
  if (!resp?.choices?.[0]?.message) fail(`${file}/${c.id}: fixture_response.choices[0].message`);
  const tools = resp.choices[0].message.tool_calls || [];
  const names = tools.map((t) => t.function?.name).filter(Boolean);
  if (!names.includes(c.expect_tool)) {
    fail(
      `${file}/${c.id}: tool-call mismatch — expected ${c.expect_tool}, got [${names.join(", ")}]`,
    );
  }
}

const files = readdirSync(__dirname).filter((f) => f.endsWith(".json"));
if (files.length === 0) fail("no *.json fixtures");

for (const file of files) {
  const doc = JSON.parse(readFileSync(join(__dirname, file), "utf8"));
  if (doc.purpose) fail(`${file}: purpose is removed; use route`);
  assertRouteKey(doc.route, file);
  if (!Array.isArray(doc.cases) || doc.cases.length === 0) fail(`${file}: cases required`);
  for (const c of doc.cases) checkCase(file, c);
  console.log(`ok ${file} route=${doc.route} cases=${doc.cases.length}`);
}

if (!dryRun) {
  console.log("note: live-model eval is optional evidence; use --dry-run in CI");
}
console.log(dryRun ? "model-eval dry-run PASS" : "model-eval fixture PASS");
