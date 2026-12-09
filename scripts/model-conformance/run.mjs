#!/usr/bin/env node
/**
 * Provider conformance fixtures for the unified AI model gateway.
 *
 *   node scripts/model-conformance/run.mjs --dry-run
 *   node scripts/model-conformance/run.mjs --status
 *   node scripts/model-conformance/run.mjs --route conformance.chat.openai
 *
 * Dry-run validates fixtures only (CI). Live provider calls are optional
 * evidence and must never print secrets.
 */
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const dryRun = argv.includes("--dry-run");
const statusOnly = argv.includes("--status");
const routeIdx = argv.indexOf("--route");
const routeFilter = routeIdx >= 0 ? argv[routeIdx + 1] : null;

const STATUS_LABELS = new Set([
  "Ready",
  "Conformance required",
  "Contract first",
  "Config only",
]);

const BILLING_KINDS = new Set([
  "tokens",
  "per_image",
  "per_second",
  "per_character",
  "hybrid",
]);

const REQUIRED_CHECKS = new Set([
  "tools",
  "json_schema",
  "streaming_terminal_usage",
  "rate_limit_header_mapping",
  "auth",
  "quota",
  "5xx",
  "timeout",
  "malformed_response",
  "embedding",
  "rerank",
  "translation_segment_glossary",
  "image_job_mapping",
  "stt",
  "tts",
  "video_async_job",
  "realtime_session",
]);

function fail(msg) {
  console.error(`FAIL: ${msg}`);
  process.exit(1);
}

function assertRouteKey(raw, where) {
  if (!raw || typeof raw !== "string") fail(`${where}: route required`);
  const parts = raw.split(".");
  if (parts.length < 2) fail(`${where}: route needs >=2 segments (${raw})`);
  for (const part of parts) {
    if (!part) fail(`${where}: empty route segment (${raw})`);
    if (!/^[a-z][a-z0-9_]*$/.test(part)) {
      fail(`${where}: invalid route segment '${part}' in ${raw}`);
    }
  }
}

function assertNoSecrets(value, where) {
  const encoded = JSON.stringify(value);
  if (/sk-[A-Za-z0-9]{8,}/.test(encoded)) fail(`${where}: secret-like sk- material`);
  if (/"authorization"\s*:/i.test(encoded)) fail(`${where}: authorization header present`);
  if (/"api[_-]?key"\s*:\s*"/i.test(encoded)) fail(`${where}: api_key field present`);
  if (/"x-api-key"\s*:/i.test(encoded)) fail(`${where}: x-api-key present`);
}

function assertBilling(billing, where) {
  if (!billing || typeof billing !== "object") fail(`${where}: billing required`);
  if (!BILLING_KINDS.has(billing.kind)) {
    fail(`${where}: unknown billing.kind ${billing.kind}`);
  }
  const keys = Object.keys(billing).filter((k) => k !== "kind");
  switch (billing.kind) {
    case "tokens":
      if (!("input_per_million" in billing) || !("output_per_million" in billing)) {
        fail(`${where}: tokens billing needs input/output_per_million`);
      }
      break;
    case "per_image":
      if (!("price_per_image" in billing)) fail(`${where}: per_image needs price_per_image`);
      break;
    case "per_second":
      if (!("price_per_second" in billing)) fail(`${where}: per_second needs price_per_second`);
      break;
    case "per_character":
      if (!("price_per_character" in billing)) {
        fail(`${where}: per_character needs price_per_character`);
      }
      break;
    case "hybrid":
      if (keys.length < 2) fail(`${where}: hybrid billing needs multiple unit fields`);
      break;
  }
}

function validateCase(c, adapters) {
  const where = c.id || "<missing-id>";
  if (!c.id) fail("case missing id");
  assertRouteKey(c.route, where);
  if (!adapters.includes(c.adapter)) {
    fail(`${where}: adapter ${c.adapter} not in built_in_adapters`);
  }
  if (!c.operation) fail(`${where}: operation required`);
  if (!STATUS_LABELS.has(c.status)) fail(`${where}: invalid status ${c.status}`);
  if (!Array.isArray(c.checks) || c.checks.length === 0) {
    fail(`${where}: checks required`);
  }
  for (const check of c.checks) {
    if (!REQUIRED_CHECKS.has(check)) fail(`${where}: unknown check ${check}`);
  }
  assertBilling(c.billing, where);
  if (!c.fixture || typeof c.fixture !== "object") fail(`${where}: fixture required`);
  assertNoSecrets(c, where);

  if (c.operation === "chat" && c.checks.includes("tools")) {
    const body = c.fixture.body;
    const hasOpenAiTool = Boolean(body?.choices?.[0]?.message?.tool_calls?.length);
    const hasAnthropicTool = Array.isArray(body?.content)
      && body.content.some((p) => p?.type === "tool_use");
    if (!hasOpenAiTool && !hasAnthropicTool) {
      fail(`${where}: tools check needs tool_calls or tool_use`);
    }
  }
  if (c.checks.includes("rate_limit_header_mapping")) {
    const headers = c.fixture.headers || {};
    const has =
      "retry-after" in headers ||
      "x-ratelimit-remaining-requests" in headers ||
      "anthropic-ratelimit-requests-remaining" in headers;
    if (!has) fail(`${where}: rate_limit_header_mapping needs mapped headers`);
  }
  if (c.fixture.expect_error_code && typeof c.fixture.expect_error_code !== "string") {
    fail(`${where}: expect_error_code must be string`);
  }
  if (c.checks.includes("video_async_job") && !c.fixture.job?.async) {
    fail(`${where}: video_async_job requires fixture.job.async=true`);
  }
}

const doc = JSON.parse(
  readFileSync(join(__dirname, "fixtures", "routes.json"), "utf8"),
);

if (!Array.isArray(doc.built_in_adapters) || doc.built_in_adapters.length === 0) {
  fail("built_in_adapters required");
}
if (!Array.isArray(doc.cases) || doc.cases.length === 0) fail("cases required");

const cases = routeFilter
  ? doc.cases.filter((c) => c.route === routeFilter)
  : doc.cases;
if (routeFilter && cases.length === 0) fail(`no cases for --route ${routeFilter}`);

const coveredAdapters = new Set();
const coveredOps = new Set();
const coveredChecks = new Set();
const statusCounts = Object.fromEntries([...STATUS_LABELS].map((s) => [s, 0]));

for (const c of cases) {
  validateCase(c, doc.built_in_adapters);
  coveredAdapters.add(c.adapter);
  coveredOps.add(c.operation);
  for (const check of c.checks) coveredChecks.add(check);
  statusCounts[c.status] += 1;
  console.log(
    `ok ${c.id} route=${c.route} adapter=${c.adapter} operation=${c.operation} status=${c.status}`,
  );
}

for (const adapter of doc.built_in_adapters) {
  if (!coveredAdapters.has(adapter)) {
    fail(`built-in adapter ${adapter} has no fixture coverage`);
  }
}

const requiredOps = [
  "chat",
  "embedding",
  "rerank",
  "translation",
  "image_generation",
  "speech_to_text",
  "text_to_speech",
  "video_generation",
  "realtime",
];
for (const op of requiredOps) {
  if (!coveredOps.has(op)) fail(`operation ${op} has no fixture coverage`);
}

const chatProtocols = ["openai_chat", "openai_responses", "anthropic_messages"];
for (const adapter of chatProtocols) {
  if (!cases.some((c) => c.adapter === adapter && c.operation === "chat")) {
    fail(`chat protocol adapter ${adapter} missing`);
  }
}

for (const check of [
  "tools",
  "json_schema",
  "streaming_terminal_usage",
  "rate_limit_header_mapping",
  "auth",
  "quota",
  "5xx",
  "timeout",
  "malformed_response",
  "embedding",
  "rerank",
  "translation_segment_glossary",
  "image_job_mapping",
  "stt",
  "tts",
  "video_async_job",
  "realtime_session",
]) {
  if (!coveredChecks.has(check)) fail(`required check ${check} missing`);
}

if (statusOnly || dryRun) {
  console.log("--- status summary ---");
  for (const [label, count] of Object.entries(statusCounts)) {
    console.log(`${label}: ${count}`);
  }
}

if (!dryRun && !statusOnly) {
  console.log(
    "note: live-provider conformance is optional evidence; unavailable providers must be recorded explicitly",
  );
  console.log("live-provider checks: unavailable (CI uses --dry-run)");
}

console.log(
  dryRun
    ? "model-conformance dry-run PASS"
    : statusOnly
      ? "model-conformance status PASS"
      : "model-conformance fixture PASS",
);
