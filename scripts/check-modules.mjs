#!/usr/bin/env node
/**
 * Single module table drift gate (Plan 2 Task 1) + ModuleKind catalog shape
 * (ADR-030 / W1a).
 *
 * Compares `modules.toml` to workspace members, host features, bundle rows,
 * optional `-api` crate versions, and `forge-admin --list-modules` (or fixture
 * `registry.txt`). Live checks also run `export-module-catalog --all-features`
 * and validate `{id, module_kind, hosts}` (no kind mirror in modules.toml).
 *
 * Usage:
 *   node scripts/check-modules.mjs
 *   node scripts/check-modules.mjs --fixture missing-feature
 *   node scripts/check-modules.mjs --fixture valid
 */
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "..");
const FIXTURE_ROOT = join(__dirname, "check-modules.fixtures");

const args = process.argv.slice(2);
const fixtureIdx = args.indexOf("--fixture");
const fixtureName =
  fixtureIdx >= 0 && args[fixtureIdx + 1] ? args[fixtureIdx + 1] : null;

const ROOT = fixtureName ? resolve(FIXTURE_ROOT, fixtureName) : REPO_ROOT;
const HOST_CARGO = join(ROOT, "apps/forge-admin/server/Cargo.toml");
const WORKSPACE_CARGO = join(ROOT, "Cargo.toml");
const MODULES_TOML = join(ROOT, "modules.toml");
const BUNDLES_DIR = join(ROOT, "bundles");
const REGISTRY_STUB = join(ROOT, "registry.txt");

const violations = [];

function fail(msg) {
  violations.push(msg);
}

function read(path) {
  return readFileSync(path, "utf8");
}

/** Minimal TOML table-array parser for `[[module]]` / `[[modules]]` entries. */
function parseTableArray(raw, header) {
  const blocks = [];
  const re = new RegExp(
    String.raw`\[\[${header}\]\]\s*([\s\S]*?)(?=\n\[\[|\n\[|\s*$)`,
    "g",
  );
  let m;
  while ((m = re.exec(raw)) !== null) {
    const body = m[1];
    const row = {};
    for (const line of body.split(/\r?\n/)) {
      const trimmed = line.trim();
      if (!trimmed || trimmed.startsWith("#")) continue;
      const eq = trimmed.indexOf("=");
      if (eq < 0) continue;
      const key = trimmed.slice(0, eq).trim();
      let val = trimmed.slice(eq + 1).trim();
      if (val.startsWith("[") && val.endsWith("]")) {
        const inner = val.slice(1, -1).trim();
        row[key] = inner
          ? inner.split(",").map((s) => s.trim().replace(/^"|"$/g, ""))
          : [];
      } else {
        row[key] = val.replace(/^"|"$/g, "");
      }
    }
    blocks.push(row);
  }
  return blocks;
}

function parseWorkspaceMembers(raw) {
  const m = raw.match(/members\s*=\s*\[([\s\S]*?)\]/);
  if (!m) return [];
  return [...m[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]);
}

function parseFeatureNames(raw) {
  const m = raw.match(/\[features\]([\s\S]*?)(?=\n\[|$)/);
  if (!m) return new Set();
  const names = new Set();
  for (const line of m[1].split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    const eq = trimmed.indexOf("=");
    if (eq < 0) continue;
    names.add(trimmed.slice(0, eq).trim());
  }
  return names;
}

function parseHostDeps(raw) {
  const m = raw.match(/\[dependencies\]([\s\S]*?)(?=\n\[|$)/);
  const required = new Set();
  const optional = new Set();
  if (!m) return { required, optional };
  for (const line of m[1].split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    const eq = trimmed.indexOf("=");
    if (eq < 0) continue;
    const name = trimmed.slice(0, eq).trim();
    const val = trimmed.slice(eq + 1);
    if (/\boptional\s*=\s*true\b/.test(val)) optional.add(name);
    else required.add(name);
  }
  return { required, optional };
}

function packageVersion(crateDir) {
  const cargo = join(crateDir, "Cargo.toml");
  if (!existsSync(cargo)) return null;
  const raw = read(cargo);
  const m = raw.match(/^version\s*=\s*"([^"]+)"/m);
  if (m) return m[1];
  // workspace = true → fall back to workspace.package.version
  if (/version\.workspace\s*=\s*true/.test(raw) && existsSync(WORKSPACE_CARGO)) {
    const ws = read(WORKSPACE_CARGO);
    const wm = ws.match(/\[workspace\.package\][\s\S]*?version\s*=\s*"([^"]+)"/);
    if (wm) return wm[1];
  }
  return null;
}

function listBundleModuleIds() {
  if (!existsSync(BUNDLES_DIR)) return [];
  const ids = [];
  for (const name of readdirSync(BUNDLES_DIR)) {
    if (!name.endsWith(".bundle.toml")) continue;
    const raw = read(join(BUNDLES_DIR, name));
    for (const row of parseTableArray(raw, "modules")) {
      if (row.module) ids.push({ file: name, id: row.module });
    }
  }
  return ids;
}

const MODULE_KINDS = new Set(["platform", "app", "hosted", "internal"]);

function listRegistryIds() {
  if (fixtureName) {
    if (!existsSync(REGISTRY_STUB)) {
      fail(`fixture ${fixtureName}: missing registry.txt`);
      return [];
    }
    return read(REGISTRY_STUB)
      .split(/\r?\n/)
      .map((l) => l.trim())
      .filter((l) => l.startsWith("forge.module."))
      .sort();
  }
  try {
    const out = execFileSync(
      "cargo",
      [
        "run",
        "-q",
        "-p",
        "forge-admin-server",
        "--bin",
        "forge-admin",
        "--all-features",
        "--",
        "--list-modules",
      ],
      {
        cwd: ROOT,
        encoding: "utf8",
        stdio: ["ignore", "pipe", "pipe"],
      },
    );
    return out
      .split(/\r?\n/)
      .map((l) => l.trim())
      .filter((l) => l.startsWith("forge.module."))
      .sort();
  } catch (e) {
    fail(`forge-admin --list-modules failed: ${e.message || e}`);
    return [];
  }
}

/** Live-only: descriptors via export-module-catalog (no toml kind mirror). */
function validateModuleCatalog(tableIds) {
  if (fixtureName) return;
  let raw;
  try {
    raw = execFileSync(
      "cargo",
      [
        "run",
        "-q",
        "-p",
        "forge-admin-server",
        "--bin",
        "export-module-catalog",
        "--all-features",
      ],
      {
        cwd: ROOT,
        encoding: "utf8",
        stdio: ["ignore", "pipe", "pipe"],
      },
    );
  } catch (e) {
    fail(`export-module-catalog failed: ${e.message || e}`);
    return;
  }

  let rows;
  try {
    rows = JSON.parse(raw);
  } catch (e) {
    fail(`export-module-catalog produced invalid JSON: ${e.message || e}`);
    return;
  }
  if (!Array.isArray(rows)) {
    fail("export-module-catalog must emit a JSON array");
    return;
  }

  const seen = new Set();
  for (const row of rows) {
    if (!row || typeof row !== "object") {
      fail("catalog row must be an object");
      continue;
    }
    const id = row.id;
    const kind = row.module_kind;
    const hosts = row.hosts;
    if (typeof id !== "string" || !id.startsWith("forge.module.")) {
      fail(`catalog row missing forge.module.* id: ${JSON.stringify(row)}`);
      continue;
    }
    if (seen.has(id)) {
      fail(`duplicate catalog id: ${id}`);
    }
    seen.add(id);
    if (!MODULE_KINDS.has(kind)) {
      fail(`${id}: invalid module_kind '${kind}'`);
    }
    if (!Array.isArray(hosts) || hosts.some((h) => typeof h !== "string")) {
      fail(`${id}: hosts must be a string array`);
      continue;
    }
    if (kind === "hosted") {
      if (hosts.length === 0) {
        fail(`${id}: hosted module must declare hosts`);
      }
      if (hosts.includes(id)) {
        fail(`${id}: hosted module must not host itself`);
      }
    } else if (hosts.length > 0) {
      fail(`${id}: non-hosted module_kind '${kind}' must have empty hosts`);
    }
  }

  for (const id of tableIds) {
    if (!seen.has(id)) {
      fail(`modules.toml id '${id}' missing from export-module-catalog (--all-features)`);
    }
  }
  for (const id of seen) {
    if (!tableIds.has(id)) {
      fail(`catalog id '${id}' not listed in modules.toml`);
    }
  }
}

/** Resolve unique nested workspace member: crates/modules/<kind>/<crate>. */
function crateMemberPath(crateName, memberSet) {
  const matches = [...memberSet]
    .map((m) => m.replaceAll("\\", "/"))
    .filter(
      (norm) =>
        /^crates\/modules\/(platform|app|hosted|internal)\/[^/]+$/.test(norm) &&
        norm.endsWith(`/${crateName}`),
    );
  if (matches.length !== 1) return null;
  return matches[0];
}

function main() {
  if (fixtureName && !existsSync(ROOT)) {
    console.error(`unknown fixture: ${fixtureName}`);
    process.exit(1);
  }
  if (!existsSync(MODULES_TOML)) {
    fail(`missing modules.toml at ${MODULES_TOML}`);
    report();
    return;
  }
  if (!existsSync(WORKSPACE_CARGO)) {
    fail(`missing workspace Cargo.toml at ${WORKSPACE_CARGO}`);
  }
  if (!existsSync(HOST_CARGO)) {
    fail(`missing host Cargo.toml at ${HOST_CARGO}`);
  }

  const modules = parseTableArray(read(MODULES_TOML), "module");
  if (modules.length === 0) {
    fail("modules.toml has no [[module]] entries");
  }

  const members = existsSync(WORKSPACE_CARGO)
    ? parseWorkspaceMembers(read(WORKSPACE_CARGO))
    : [];
  const memberSet = new Set(members);
  const hostRaw = existsSync(HOST_CARGO) ? read(HOST_CARGO) : "";
  const features = parseFeatureNames(hostRaw);
  const deps = parseHostDeps(hostRaw);
  const tableIds = new Set();

  for (const mod of modules) {
    const id = mod.id || "";
    const crateName = mod.crate || "";
    const feature = mod.feature || "";
    const api = mod.api || "";
    const contractVersion = mod.contract_version || "";

    if (!id.startsWith("forge.module.")) {
      fail(`module id must be forge.module.*: ${id || "(empty)"}`);
    }
    if (tableIds.has(id)) {
      fail(`duplicate module id in modules.toml: ${id}`);
    }
    tableIds.add(id);

    if (!crateName) {
      fail(`${id}: missing crate`);
      continue;
    }

    const memberPath = crateMemberPath(crateName, memberSet);
    if (!memberPath) {
      fail(
        `${id}: crate '${crateName}' is not a unique crates/modules/*/${crateName} workspace member`,
      );
    }

    if (feature) {
      if (!features.has(feature)) {
        fail(
          `${id}: host feature '${feature}' missing from apps/forge-admin/server/Cargo.toml`,
        );
      }
      if (!deps.optional.has(crateName) && !deps.required.has(crateName)) {
        // Feature may reference dep:crate; still require the package appear under deps.
        fail(
          `${id}: crate '${crateName}' not declared in host dependencies (feature '${feature}')`,
        );
      }
    } else {
      if (!deps.required.has(crateName)) {
        fail(
          `${id}: always-on module crate '${crateName}' must be a non-optional host dependency`,
        );
      }
    }

    if (api) {
      const apiPath = crateMemberPath(api, memberSet);
      if (!apiPath) {
        fail(
          `${id}: api crate '${api}' is not a unique crates/modules/*/${api} workspace member`,
        );
      } else if (contractVersion) {
        const ver = packageVersion(join(ROOT, apiPath));
        if (ver && ver !== contractVersion) {
          fail(
            `${id}: contract_version '${contractVersion}' != api crate version '${ver}'`,
          );
        }
      }
    }
  }

  for (const { file, id } of listBundleModuleIds()) {
    if (!tableIds.has(id)) {
      fail(`bundle ${file} references unknown module id '${id}' (not in modules.toml)`);
    }
  }

  const registry = listRegistryIds();
  const tableSorted = [...tableIds].sort();
  const regSorted = [...registry].sort();
  if (tableSorted.join("\n") !== regSorted.join("\n")) {
    fail(
      `registry ids disagree with modules.toml\n  table: ${tableSorted.join(", ")}\n  registry: ${regSorted.join(", ") || "(empty)"}`,
    );
  }

  validateModuleCatalog(tableIds);

  report();
}

function report() {
  if (violations.length > 0) {
    console.error("check-modules violations:");
    for (const v of violations) console.error(`  ${v}`);
    process.exit(1);
  }
  const label = fixtureName ? `fixture OK: ${fixtureName}` : "OK";
  console.log(`check-modules ${label}`);
}

main();
