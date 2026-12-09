#!/usr/bin/env node
/**
 * Fail closed if Agent/Assistant production code reintroduces forbidden
 * legacy stacks or external Agent runtimes (Task 13).
 *
 *   node scripts/check-agent-runtime-boundaries.mjs
 */
import { execSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const root = process.cwd();

function fail(msg) {
  console.error(`FAIL: ${msg}`);
  process.exit(1);
}

function walk(dir, out = []) {
  if (!existsSync(dir)) return out;
  for (const name of readdirSync(dir)) {
    if (name === "target" || name === "node_modules" || name === ".git") continue;
    const p = join(dir, name);
    const st = statSync(p);
    if (st.isDirectory()) walk(p, out);
    else if (/\.(rs|toml|ts|tsx|mjs|js)$/.test(name)) out.push(p);
  }
  return out;
}

const forbiddenProduction = [
  { re: /\bModelLoop\b/, note: "ModelLoop" },
  { re: /\bGatewayModelLoop\b/, note: "GatewayModelLoop" },
  { re: /\bAgentRunner\b/, note: "AgentRunner" },
  { re: /\bScriptPlanner\b/, note: "ScriptPlanner" },
  { re: /\bMemoryCheckpointer\b/, note: "MemoryCheckpointer" },
  { re: /\bLegacyUnspecified\b/, note: "LegacyUnspecified" },
  { re: /\/admin\/assistant\/chat\b/, note: "/admin/assistant/chat" },
  { re: /\bassistant_conversation\b/, note: "assistant_conversation" },
  { re: /\bfn chat\s*\(/, note: "legacy chat()" },
  { re: /\bConfirmationStore\b/, note: "ConfirmationStore" },
  { re: /\bMemoryConversationStore\b/, note: "MemoryConversationStore" },
  { re: /\bStubStreamingModel\b/, note: "StubStreamingModel" },
  { re: /\bmemory_stub\b/, note: "memory_stub" },
  { re: /\btest_authority(?:_with_tools)?\b/, note: "test_authority fixture" },
  { re: /\bassistant_tool_fixture\b/, note: "assistant_tool_fixture" },
  { re: /\bNoopHandler\b/, note: "NoopHandler" },
  { re: /\bAgentStoreFuture\b/, note: "AgentStoreFuture compatibility alias" },
  { re: /\bModuleDependencyKind\b/, note: "ModuleDependencyKind compatibility alias" },
];

const forbiddenDeps = [
  /langchain/i,
  /langgraph/i,
  /llama[_-]?index/i,
  /autogen/i,
];

const scanRoots = [
  "crates/runtime/forge-agent/src",
  "crates/contracts/forge-contracts/src/agent",
  "crates/kernel/forge-kernel/src/module",
  "crates/runtime/forge-assistant/src",
  "crates/modules/forge-module-assistant/src",
  "apps/forge-admin/server/src",
  "apps/forge-admin/web/src/admin/modules/assistant",
];

const allowPathHints = [
  "check-agent-runtime-boundaries",
  "docs/",
  "archive/",
  "superpowers/",
  "CHANGELOG",
];

let hits = 0;
for (const rel of scanRoots) {
  const abs = join(root, rel);
  for (const file of walk(abs)) {
    const text = readFileSync(file, "utf8");
    const relFile = relative(root, file).replace(/\\/g, "/");
    if (allowPathHints.some((h) => relFile.includes(h))) continue;
    for (const { re, note } of forbiddenProduction) {
      if (re.test(text)) {
        // DROP TABLE migration intentionally mentions assistant_conversation.
        if (
          note === "assistant_conversation" &&
          /DROP TABLE IF EXISTS assistant_conversation/.test(text)
        ) {
          continue;
        }
        // Test assertions that the old route is absent are allowed.
        if (
          note === "/admin/assistant/chat" &&
          /old_chat|absent|NOT_FOUND|is_absent/.test(text)
        ) {
          continue;
        }
        console.error(`forbidden ${note} in ${relFile}`);
        hits += 1;
      }
    }
  }
}

// Cargo dependency scan
const cargoTomls = walk(join(root, "crates"))
  .concat(walk(join(root, "apps")))
  .filter((p) => p.endsWith("Cargo.toml"));
for (const file of cargoTomls) {
  const text = readFileSync(file, "utf8");
  const relFile = relative(root, file).replace(/\\/g, "/");
  for (const re of forbiddenDeps) {
    if (re.test(text)) {
      console.error(`forbidden dependency match ${re} in ${relFile}`);
      hits += 1;
    }
  }
}

if (existsSync(join(root, "crates/adapters/forge-agent-rig"))) {
  fail("crates/adapters/forge-agent-rig must remain deleted");
}

// Ensure transition/effect authority symbols still exist.
const transition = join(root, "crates/runtime/forge-agent/src/transition.rs");
const effect = join(root, "crates/runtime/forge-agent/src/effect.rs");
if (!existsSync(transition) || !existsSync(effect)) {
  fail("AgentTransition/AgentEffect modules missing");
}
const transitionSrc = readFileSync(transition, "utf8");
if (!/enum AgentTransition/.test(transitionSrc) && !/pub enum AgentTransition/.test(transitionSrc)) {
  // may be re-exported; check contracts
  const contracts = readFileSync(
    join(root, "crates/runtime/forge-agent/src/lib.rs"),
    "utf8",
  );
  if (!/AgentTransition/.test(contracts)) {
    fail("AgentTransition authority missing from forge-agent");
  }
}

if (hits > 0) fail(`${hits} forbidden production symbol(s)`);
console.log("check-agent-runtime-boundaries PASS");
