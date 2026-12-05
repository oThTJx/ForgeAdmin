#!/usr/bin/env node
/**
 * Deterministic model-eval gate (Plan 3A Task 6).
 * --dry-run: validate fixtures only (no live model).
 */
const fs = require("fs");
const path = require("path");

const dryRun = process.argv.includes("--dry-run");
const dir = __dirname;

function toolNames(c) {
  const tools = (c.fixture_response && c.fixture_response.tool_calls) || [];
  return tools.map((t) => t.name);
}

function caseError(file, c) {
  const names = toolNames(c);
  if (c.expect_tool == null || c.expect_tool === undefined) {
    if (names.length !== 0) {
      return `${file}/${c.id}: expected no tool, got ${names.join(",")}`;
    }
  } else if (!names.includes(c.expect_tool)) {
    return `${file}/${c.id}: expected tool ${c.expect_tool}, got ${names.join(",") || "(none)"}`;
  }
  return null;
}

const files = fs.readdirSync(dir).filter((f) => f.endsWith(".json"));
if (files.length === 0) {
  console.error("FAIL: no eval fixtures");
  process.exit(1);
}

let cases = 0;
for (const file of files) {
  const doc = JSON.parse(fs.readFileSync(path.join(dir, file), "utf8"));
  if (!doc.purpose || !Array.isArray(doc.cases)) {
    console.error(`FAIL: ${file}: missing purpose/cases`);
    process.exit(1);
  }
  for (const c of doc.cases) {
    cases += 1;
    const err = caseError(file, c);
    if (err) {
      console.error(`FAIL: ${err}`);
      process.exit(1);
    }
  }
}

const mismatch = caseError("self-test", {
  id: "mismatch",
  expect_tool: "orders.list",
  fixture_response: { tool_calls: [{ name: "wrong.tool" }] },
});
if (!mismatch) {
  console.error("FAIL: mismatch detection broken");
  process.exit(1);
}

console.log(
  dryRun
    ? `model-eval dry-run OK (${cases} cases, ${files.length} fixtures)`
    : `model-eval OK (${cases} cases) — live model run not configured`,
);
process.exit(0);
