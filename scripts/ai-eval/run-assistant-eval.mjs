#!/usr/bin/env node
/**
 * Deterministic assistant eval gate (Tasks 12).
 *
 *   node scripts/ai-eval/run-assistant-eval.mjs --dry-run
 *   node scripts/ai-eval/run-assistant-eval.mjs --execute
 *
 * Validates legacy golden cases under assistant/ plus the runtime matrix in
 * fixtures/assistant-runtime.json (provider-free). `--execute` runs the
 * cargo smoke tests that back a subset of matrix ids.
 */
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";

const __dirname = dirname(fileURLToPath(import.meta.url));
const casesDir = join(__dirname, "assistant");
const runtimeFixture = join(__dirname, "fixtures", "assistant-runtime.json");
const dryRun = process.argv.includes("--dry-run");
const execute = process.argv.includes("--execute");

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

function fail(msg) {
  console.error(`FAIL: ${msg}`);
  process.exit(1);
}

function checkLegacyCase(file, c) {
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
}

const files = readdirSync(casesDir)
  .filter((f) => f.endsWith(".json"))
  .sort();
if (files.length === 0) fail("no assistant/*.json fixtures");

for (const file of files) {
  const doc = JSON.parse(readFileSync(join(casesDir, file), "utf8"));
  checkLegacyCase(file, doc);
  console.log(`ok ${file} id=${doc.id} audience=${doc.audience}`);
}

checkRuntimeMatrix();

for (const id of EXECUTED_SMOKE_IDS) {
  console.log(`ok smoke-covered id=${id}`);
}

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
    fail("cargo matrix_case_ smoke failed");
  }
  console.log(`ok cargo smoke cases=${EXECUTED_SMOKE_IDS.length}`);
} else if (!dryRun) {
  console.log(
    "note: pass --execute to run cargo test -p forge-assistant --test turn matrix_case_",
  );
}
console.log(
  dryRun
    ? "assistant-eval dry-run PASS"
    : execute
      ? "assistant-eval execute PASS"
      : "assistant-eval fixture PASS",
);
