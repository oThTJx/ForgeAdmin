#!/usr/bin/env node
/**
 * Fail closed if the legacy Purpose / ModelGateway AI path remains after cutover.
 *
 * Usage: node scripts/check-ai-cutover.mjs
 */
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "..");

const FORBIDDEN_FILES = [
  "crates/runtime/forge-model/src/config.rs",
  "crates/runtime/forge-model/src/openai_compat.rs",
  "crates/runtime/forge-model/src/provider.rs",
  "crates/runtime/forge-model/src/registry.rs",
  "crates/runtime/forge-model/src/router.rs",
  "crates/runtime/forge-model/src/executor.rs",
  "crates/runtime/forge-model/src/usage.rs",
  "crates/runtime/forge-model/tests/config.rs",
  "crates/runtime/forge-model/tests/fallback.rs",
  "crates/runtime/forge-model/tests/gateway.rs",
  "crates/runtime/forge-model/tests/provider.rs",
  "crates/runtime/forge-model/tests/router.rs",
  "crates/runtime/forge-model/tests/usage.rs",
  "apps/forge-admin/server/src/ai_policy.rs",
  "apps/forge-admin/server/src/http/ai_policy.rs",
  "apps/forge-admin/server/src/wiring/ai_gateway.rs",
];

/** Symbol / path bans in product Rust sources (not docs/archive/plans). */
const BANNED = [
  { re: /\bPurpose\b/, reason: "closed Purpose enum must not remain" },
  { re: /\bCompletionRequest\b/, reason: "legacy CompletionRequest must not remain" },
  { re: /\bOpenAiCompatProvider\b/, reason: "legacy OpenAiCompatProvider must not remain" },
  { re: /\bbuild_ai_policy\b/, reason: "legacy build_ai_policy must not remain" },
  { re: /\breload_model_gateway\b/, reason: "legacy reload_model_gateway must not remain" },
  { re: /\bSharedModelGateway\b/, reason: "legacy SharedModelGateway must not remain" },
  { re: /\bSharedAiConfig\b/, reason: "legacy SharedAiConfig must not remain" },
  { re: /\bload_ai_config\b/, reason: "legacy load_ai_config must not remain" },
  { re: /\bAiPolicyStore\b/, reason: "legacy AiPolicyStore must not remain" },
  { re: /mod\s+ai_policy\b/, reason: "ai_policy module must not remain" },
  { re: /mod\s+ai_gateway\b/, reason: "ai_gateway wiring module must not remain" },
  { re: /http::ai_policy/, reason: "http::ai_policy mount must not remain" },
  { re: /\[ai\.purposes\]/, reason: "legacy [ai.purposes] profile keys must not remain" },
  { re: /api_key_env\s*=/, reason: "legacy api_key_env profile keys must not remain" },
  { re: /\[\[ai\.models\]\]/, reason: "legacy [[ai.models]] profile keys must not remain" },
];

const SCAN_ROOTS = [
  "apps/forge-admin/server/src",
  "apps/forge-admin/profile.toml",
  "crates/runtime/forge-model/src",
  "crates/runtime/forge-assistant/src",
  "crates/modules/platform/forge-module-ai/src",
];

const SKIP_DIR_NAMES = new Set(["target", "node_modules", ".git"]);

function walk(path, out = []) {
  if (!existsSync(path)) return out;
  const st = statSync(path);
  if (st.isFile()) {
    out.push(path);
    return out;
  }
  for (const name of readdirSync(path)) {
    if (SKIP_DIR_NAMES.has(name)) continue;
    walk(join(path, name), out);
  }
  return out;
}

function shouldScan(file) {
  return file.endsWith(".rs") || file.endsWith(".toml");
}

const failures = [];

for (const rel of FORBIDDEN_FILES) {
  const abs = join(REPO_ROOT, rel);
  if (existsSync(abs)) {
    failures.push(`forbidden file still present: ${rel}`);
  }
}

const files = [];
for (const root of SCAN_ROOTS) {
  const absRoot = join(REPO_ROOT, root);
  if (!existsSync(absRoot)) {
    failures.push(`SCAN_ROOT missing (fail-closed): ${root}`);
    continue;
  }
  walk(absRoot, files);
}

for (const abs of files) {
  if (!shouldScan(abs)) continue;
  const rel = relative(REPO_ROOT, abs).replaceAll("\\", "/");
  // Allow mentioning cutover history only in comments inside the cutover gate itself — not needed.
  const text = readFileSync(abs, "utf8");
  for (const ban of BANNED) {
    if (ban.re.test(text)) {
      failures.push(`${rel}: ${ban.reason} (matched ${ban.re})`);
    }
  }
}

// Production host must not bind the test-only NoopAiGateway.
const HOST_RS = join(REPO_ROOT, "apps/forge-admin/server/src/host.rs");
if (existsSync(HOST_RS)) {
  const hostText = readFileSync(HOST_RS, "utf8");
  if (/\bNoopAiGateway\b/.test(hostText)) {
    failures.push(
      "apps/forge-admin/server/src/host.rs: production host must not bind NoopAiGateway",
    );
  }
  if (!/ai_runtime::build/.test(hostText)) {
    failures.push(
      "apps/forge-admin/server/src/host.rs: missing ai_runtime::build wiring for UnifiedModelGateway",
    );
  }
}

const AI_RUNTIME = join(
  REPO_ROOT,
  "apps/forge-admin/server/src/wiring/ai_runtime.rs",
);
if (!existsSync(AI_RUNTIME)) {
  failures.push(
    "apps/forge-admin/server/src/wiring/ai_runtime.rs: required production gateway wiring missing",
  );
}

if (failures.length) {
  console.error("AI cutover gate FAILED:\n");
  for (const f of failures) console.error(` - ${f}`);
  process.exit(1);
}

console.log("AI cutover gate OK.");
