#!/usr/bin/env node
// SKU 操作面：profile 的 [compile].features 是构建参数单一来源。
// --check 校验同一 profile 内 bundles 启用模块的 feature 覆盖。
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));

function parseValue(raw) {
  const s = raw.replace(/\s+#.*$/, "").trim();
  if (s.startsWith("[")) return [...s.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  if (s === "true") return true;
  if (s === "false") return false;
  return s.replace(/^"|"$/g, "");
}

function parseToml(text) {
  const tables = {};
  let current = tables;
  let pendingKey = null;
  let pendingBuf = "";
  for (const line of text.split(/\r?\n/)) {
    const t = line.trim();
    if (!t || t.startsWith("#")) continue;
    if (pendingKey !== null) {
      pendingBuf += ` ${t}`;
      if (t.includes("]")) {
        current[pendingKey] = parseValue(pendingBuf);
        pendingKey = null;
        pendingBuf = "";
      }
      continue;
    }
    const arrayHead = t.match(/^\[\[([^\]]+)\]\]$/);
    if (arrayHead) {
      tables[arrayHead[1]] = tables[arrayHead[1]] ?? [];
      current = {};
      tables[arrayHead[1]].push(current);
      continue;
    }
    const head = t.match(/^\[([^\]]+)\]$/);
    if (head) {
      tables[head[1]] = tables[head[1]] ?? {};
      current = tables[head[1]];
      continue;
    }
    const kv = t.match(/^([\w-]+)\s*=\s*(.+)$/);
    if (kv) {
      const raw = kv[2].replace(/\s+#.*$/, "").trim();
      // Multi-line string arrays: features = [\n  "a",\n  "b",\n]
      if (raw.startsWith("[") && !raw.includes("]")) {
        pendingKey = kv[1];
        pendingBuf = raw;
        continue;
      }
      current[kv[1]] = parseValue(kv[2]);
    }
  }
  return tables;
}

function loadProfile(path) {
  const tables = parseToml(readFileSync(path, "utf8"));
  return {
    name: tables.name,
    bundles: tables.bundles ?? [],
    modules: tables.modules ?? [],
    compileFeatures: tables.compile?.features ?? [],
  };
}

// --check <profilePath>：profile/bundles 启用的模块，其 feature 必须在 [compile].features 内。
// 恒链接模块（modules.toml feature = ""）跳过。缺失即失败（编制期，早于运行期 require_feature）。
function check(profilePath) {
  const profile = loadProfile(profilePath);
  const features = new Set(profile.compileFeatures);
  const modules = parseToml(readFileSync(join(root, "modules.toml"), "utf8")).module ?? [];
  const featureOf = new Map(modules.map((m) => [m.id, m.feature ?? ""]));
  const ids = new Set();
  for (const bundle of profile.bundles) {
    const file = parseToml(readFileSync(join(root, "bundles", `${bundle}.bundle.toml`), "utf8"));
    for (const row of file.modules ?? []) if (row.enable === true) ids.add(row.module);
  }
  for (const row of profile.modules) if (row.enable === true) ids.add(row.module);
  const missing = [];
  for (const id of ids) {
    const feature = featureOf.get(id);
    if (feature === undefined) missing.push(`${id} (not in modules.toml)`);
    else if (feature && !features.has(feature)) missing.push(`${id} -> ${feature}`);
  }
  if (missing.length) throw new Error(`profile ${profile.name} misses features: ${missing.join(", ")}`);
  console.log(`profile ${profile.name} covers ${ids.size} enabled module(s)`);
}

const args = process.argv.slice(2);
if (args[0] === "--print-features") {
  console.log(loadProfile(args[1]).compileFeatures.join(","));
} else if (args[0] === "--check") {
  check(args[1]);
} else if (args[0]) {
  const profile = loadProfile(args[0]);
  const features = profile.compileFeatures.join(",");
  console.log(`cargo build -p forge-admin-server --release --no-default-features --features "${features}"`);
  console.log(`cargo run -p forge-admin-server --bin export-admin-schema --no-default-features --features "${features}" -- apps/forge-admin/web/src/spec/admin-schema.json`);
} else {
  console.error("usage: build-profile.mjs <profile.toml> | --print-features <profile.toml> | --check <profile.toml>");
  process.exit(1);
}
