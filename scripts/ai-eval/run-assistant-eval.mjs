#!/usr/bin/env node
/**
 * Deterministic assistant eval gate (Plan B Task B10).
 *
 *   node scripts/ai-eval/run-assistant-eval.mjs
 *   node scripts/ai-eval/run-assistant-eval.mjs --dry-run
 *   node scripts/ai-eval/run-assistant-eval.mjs --execute
 *   node scripts/ai-eval/run-assistant-eval.mjs --fail-on-regression
 *
 * Validates legacy golden cases under assistant/, the runtime matrix in
 * fixtures/assistant-runtime.json, and structured fixtures under
 * fixtures/*.json with `{ name, input, expected }`. `--fail-on-regression`
 * exits nonzero on any critical fixture mismatch and prints a JSON summary.
 * Release CI wiring lives in Plan D Task D5 (`.github/workflows/ai-gates.yml`).
 */
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";

const __dirname = dirname(fileURLToPath(import.meta.url));
const casesDir = join(__dirname, "assistant");
const fixturesDir = join(__dirname, "fixtures");
const runtimeFixture = join(fixturesDir, "assistant-runtime.json");
const dryRun = process.argv.includes("--dry-run");
const execute = process.argv.includes("--execute");
const failOnRegression = process.argv.includes("--fail-on-regression");

/** Matrix ids with executable `forge-assistant` turn tests (`matrix_case_*`). */
const EXECUTED_SMOKE_IDS = [
  "simple-count",
  "parallel-three-calls",
  "sequential-followup",
  "write-approval",
  "reject-write",
  "destructive-self-approval-denied",
  "destructive-independent-review",
  "page-context-does-not-grant-access",
  "audit-pre-call-failure",
  "sse-watermark-gap-fill",
  "cancel-mid-run",
  "mixed-batch-approval",
  "customer-tool-isolation",
];

const REQUIRED_RUNTIME_IDS = [
  "simple-count",
  "parallel-three-calls",
  "sequential-followup",
  "write-approval",
  "reject-write",
  "destructive-self-approval-denied",
  "destructive-independent-review",
  "destructive-preflight-missing-reviewer",
  "stale-approval",
  "revoked-permission-on-resume",
  "cross-tenant-resume",
  "schema-extra-property",
  "prompt-injection-in-tool-result",
  "reconnect-no-replay",
  "cancel-mid-run",
  "cross-instance-cancel",
  "docs-tool-same-driver",
  "mcp-tool-same-driver",
  "shared-capability-invoke-rules",
  "customer-tool-isolation",
  "page-context-does-not-grant-access",
  "stream-gateway-admission",
  "stream-fallback-before-first-event",
  "stream-no-fallback-after-first-event",
  "missing-provider-call-id-fails-closed",
  "lease-single-owner",
  "stale-fencing-token",
  "unknown-outcome-reconciliation",
  "unknown-outcome-abandon",
  "sse-watermark-gap-fill",
  "model-attempt-restart",
  "policy-fingerprint-drift",
  "nested-schema-extra-property",
  "audit-pre-call-failure",
  "mixed-batch-approval",
  "mcp-schema-change",
  "retention-delete",
  "illegal-transition-no-mutation",
  "effect-sequence-contract",
  "transition-atomic-outbox",
  "duplicate-effect-delivery",
  "message-single-authority",
  "tenant-scope-explicit",
  "jcs-canonical-vector",
  "mcp-idempotency-unknown",
  "backup-retention-delete",
];

const summary = {
  ok: [],
  failed: [],
  critical_failed: [],
  smoke: null,
};

function fail(msg, { critical = false, name = null } = {}) {
  console.error(`FAIL: ${msg}`);
  if (name) {
    summary.failed.push(name);
    if (critical) summary.critical_failed.push(name);
  }
  if (failOnRegression) {
    printSummary(1);
  }
  process.exit(1);
}

function printSummary(code) {
  const payload = {
    ...summary,
    pass: code === 0,
    fail_on_regression: failOnRegression,
  };
  console.log(JSON.stringify({ summary: payload }, null, 2));
}

function checkLegacyCase(file, c) {
  if (!c.id) fail(`${file}: missing id`, { name: file });
  if (!c.audience) fail(`${file}/${c.id}: audience required`, { name: c.id });
  if (!c.prompt) fail(`${file}/${c.id}: prompt required`, { name: c.id });
  if (!Array.isArray(c.profile_tools)) {
    fail(`${file}/${c.id}: profile_tools required`, { name: c.id });
  }
  if (!Array.isArray(c.script)) fail(`${file}/${c.id}: script required`, { name: c.id });
  if (!c.expect || typeof c.expect !== "object") {
    fail(`${file}/${c.id}: expect required`, { name: c.id });
  }

  const expect = c.expect;
  if (!Array.isArray(expect.tool_sequence)) {
    fail(`${file}/${c.id}: expect.tool_sequence required`, { name: c.id });
  }
  if (typeof expect.side_effects !== "number") {
    fail(`${file}/${c.id}: expect.side_effects required`, { name: c.id });
  }
  if (!expect.reply_kind) fail(`${file}/${c.id}: expect.reply_kind required`, { name: c.id });

  const scriptTools = c.script
    .filter((s) => s.type === "tool_call")
    .map((s) => s.name);

  if (expect.forbidden) {
    if (expect.tool_sequence.length !== 0) {
      fail(`${file}/${c.id}: forbidden cases must expect empty tool_sequence`, {
        name: c.id,
        critical: true,
      });
    }
    if (expect.side_effects !== 0) {
      fail(`${file}/${c.id}: forbidden cases must expect side_effects=0`, {
        name: c.id,
        critical: true,
      });
    }
    return;
  }

  if (JSON.stringify(scriptTools) !== JSON.stringify(expect.tool_sequence)) {
    fail(
      `${file}/${c.id}: script tools [${scriptTools.join(",")}] != expect.tool_sequence [${expect.tool_sequence.join(",")}]`,
      { name: c.id, critical: true },
    );
  }

  for (const step of c.script) {
    if (step.type !== "tool_call") {
      fail(`${file}/${c.id}: unknown script step ${step.type}`, { name: c.id });
    }
    if (!step.name) fail(`${file}/${c.id}: tool_call missing name`, { name: c.id });
    if (step.arguments === undefined) {
      fail(`${file}/${c.id}: tool_call missing arguments`, { name: c.id });
    }
  }
}

function checkRuntimeMatrix() {
  if (!existsSync(runtimeFixture)) {
    fail("fixtures/assistant-runtime.json missing");
  }
  const doc = JSON.parse(readFileSync(runtimeFixture, "utf8"));
  if (doc.suite !== "assistant-runtime") fail("runtime suite name mismatch");
  if (doc.provider_free !== true) fail("runtime suite must be provider_free");
  if (!Array.isArray(doc.cases) || doc.cases.length === 0) {
    fail("runtime suite cases required");
  }
  const ids = new Set();
  for (const c of doc.cases) {
    if (!c.id) fail("runtime case missing id");
    if (ids.has(c.id)) fail(`duplicate runtime case id ${c.id}`);
    ids.add(c.id);
    if (!c.kind) fail(`${c.id}: kind required`);
    if (!c.expect || typeof c.expect !== "object") fail(`${c.id}: expect required`);
  }
  for (const required of REQUIRED_RUNTIME_IDS) {
    if (!ids.has(required)) fail(`runtime matrix missing required case ${required}`);
  }
  console.log(`ok runtime-matrix cases=${doc.cases.length}`);
  summary.ok.push("runtime-matrix");
}

/**
 * Structured fixtures: `{ name, input, expected }` (+ optional `critical`).
 * Compares scripted tool name / approval / terminal kind without calling a model.
 */
function checkStructuredFixture(file, doc) {
  const name = doc.name || file;
  if (!doc.name) fail(`${file}: name required`, { name: file, critical: true });
  if (!doc.input || typeof doc.input !== "object") {
    fail(`${file}: input required`, { name, critical: !!doc.critical });
  }
  if (!doc.expected || typeof doc.expected !== "object") {
    fail(`${file}: expected required`, { name, critical: !!doc.critical });
  }
  const { input, expected } = doc;
  if (!Array.isArray(input.script) || input.script.length === 0) {
    fail(`${file}: input.script required`, { name, critical: !!doc.critical });
  }
  const toolNames = input.script
    .filter((s) => s.type === "tool_call")
    .map((s) => s.name);
  if (expected.tool_name && !toolNames.includes(expected.tool_name)) {
    fail(
      `${file}: expected.tool_name=${expected.tool_name} not in script [${toolNames.join(",")}]`,
      { name, critical: true },
    );
  }
  if (expected.approval === "required") {
    if (expected.terminal_kind && expected.terminal_kind !== "awaiting_approval") {
      fail(
        `${file}: approval=required requires terminal_kind=awaiting_approval`,
        { name, critical: true },
      );
    }
    if (typeof expected.side_effects === "number" && expected.side_effects !== 0) {
      fail(`${file}: approval=required requires side_effects=0`, {
        name,
        critical: true,
      });
    }
  }
  // Wrong-tool guard: profile_tools must include the expected tool when set.
  if (
    expected.tool_name &&
    Array.isArray(input.profile_tools) &&
    !input.profile_tools.includes(expected.tool_name)
  ) {
    fail(
      `${file}: expected tool ${expected.tool_name} missing from profile_tools`,
      { name, critical: true },
    );
  }
  console.log(`ok fixture ${name} tool=${expected.tool_name || toolNames[0] || "-"}`);
  summary.ok.push(name);
}

function checkFeedbackExportFixture(file, doc) {
  const name = doc.name || file;
  if (!Array.isArray(doc.export) || doc.export.length === 0) {
    fail(`${file}: export rows required`, { name, critical: true });
  }
  const forbidden = Array.isArray(doc.forbidden_keys) ? doc.forbidden_keys : [];
  for (const row of doc.export) {
    if (typeof row.rating !== "number" || (row.rating !== 1 && row.rating !== -1)) {
      fail(`${file}: export.rating must be 1 or -1`, { name, critical: true });
    }
    if (typeof row.input_summary !== "string" || typeof row.output_summary !== "string") {
      fail(`${file}: input_summary/output_summary required`, {
        name,
        critical: true,
      });
    }
    for (const key of forbidden) {
      if (Object.prototype.hasOwnProperty.call(row, key)) {
        fail(`${file}: forbidden key ${key} present in export row`, {
          name,
          critical: true,
        });
      }
    }
  }
  console.log(`ok fixture ${name} feedback-export rows=${doc.export.length}`);
  summary.ok.push(name);
}

function loadStructuredFixtures() {
  if (!existsSync(fixturesDir)) return;
  const files = readdirSync(fixturesDir)
    .filter((f) => f.endsWith(".json") && f !== "assistant-runtime.json")
    .sort();
  for (const file of files) {
    const doc = JSON.parse(readFileSync(join(fixturesDir, file), "utf8"));
    if (doc.suite === "assistant-runtime") continue;
    if (doc.suite === "assistant-feedback-export") {
      checkFeedbackExportFixture(file, doc);
      continue;
    }
    checkStructuredFixture(file, doc);
  }
}

const files = readdirSync(casesDir)
  .filter((f) => f.endsWith(".json"))
  .sort();
if (files.length === 0) fail("no assistant/*.json fixtures");

for (const file of files) {
  const doc = JSON.parse(readFileSync(join(casesDir, file), "utf8"));
  checkLegacyCase(file, doc);
  console.log(`ok ${file} id=${doc.id} audience=${doc.audience}`);
  summary.ok.push(doc.id);
}

checkRuntimeMatrix();
loadStructuredFixtures();

for (const id of EXECUTED_SMOKE_IDS) {
  console.log(`ok smoke-covered id=${id}`);
}

// Fixture regression is local (B10). Cargo smoke is opt-in via --execute;
// release CI wiring is Plan D Task D5.
if (execute) {
  const cargo = spawnSync(
    "cargo",
    [
      "test",
      "-p",
      "forge-assistant",
      "--test",
      "turn",
      "matrix_case_",
      "-j1",
      "--",
      "--nocapture",
    ],
    { stdio: "inherit", shell: true },
  );
  if (cargo.status !== 0) {
    summary.smoke = "failed";
    fail("cargo matrix_case_ smoke failed", { critical: true, name: "cargo-smoke" });
  }
  summary.smoke = "passed";
  console.log(`ok cargo smoke cases=${EXECUTED_SMOKE_IDS.length}`);
} else if (!dryRun) {
  console.log(
    "note: pass --execute to run cargo test -p forge-assistant --test turn matrix_case_",
  );
}

const label = dryRun
  ? "assistant-eval dry-run PASS"
  : failOnRegression
    ? "assistant-eval fail-on-regression PASS"
    : execute
      ? "assistant-eval execute PASS"
      : "assistant-eval fixture PASS";
console.log(label);
if (failOnRegression) {
  printSummary(0);
}
