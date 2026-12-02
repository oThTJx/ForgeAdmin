#!/usr/bin/env node
/**
 * Canonical Admin frontend consistency gate (Plan 04 Task 8).
 *
 * Checks schema checksum wiring, menu/component-key coverage, resource→page
 * mapping, EN/ZH i18n parity, no cross-app imports, and no local admin-core /
 * admin-vue duplicates.
 *
 * Usage:
 *   node scripts/check-admin-frontends.mjs
 *   node scripts/check-admin-frontends.mjs --root scripts/fixtures/admin-frontends-ok
 *   node scripts/check-admin-frontends.mjs --expect-fail --root scripts/fixtures/admin-frontends-missing-key
 */
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "..");

const args = process.argv.slice(2);
const expectFail = args.includes("--expect-fail");
const rootIdx = args.indexOf("--root");
const ROOT = resolve(
  rootIdx >= 0 && args[rootIdx + 1] ? args[rootIdx + 1] : REPO_ROOT,
);

const SHELLS = [
  {
    name: "forge-admin-web",
    dir: "apps/forge-admin/web",
    registry: "src/plugins/registry.tsx",
    stack: "react",
  },
  {
    name: "forge-admin-web-shadcn",
    dir: "apps/forge-admin/web-shadcn",
    registry: "src/registry.tsx",
    stack: "react",
  },
  {
    name: "forge-admin-web-tailadmin",
    dir: "apps/forge-admin/web-tailadmin",
    registry: "src/registry.tsx",
    stack: "react",
  },
  {
    name: "forge-admin-web-vben",
    dir: "apps/forge-admin/web-vben",
    registry: "src/registry.ts",
    stack: "vue",
  },
  {
    name: "forge-admin-web-soybean",
    dir: "apps/forge-admin/web-soybean",
    registry: "src/registry.ts",
    stack: "vue",
  },
];

/** Schema resource id → shell component key (or null = custom / embedded page). */
const RESOURCE_COMPONENT_MAP = {
  activities: "biz.crm.activities",
  contacts: "biz.crm.contacts",
  customers: "biz.crm.customers",
  opportunities: "biz.crm.opportunities",
  orders: "biz.orders",
  products: "biz.crm.products",
  "storage.files": "ops.files",
  "system.audit": "monitor.audit",
  "system.depts": "system.depts",
  "system.dict_items": "system.dicts",
  "system.dict_types": "system.dicts",
  "system.login_logs": "monitor.login_logs",
  "system.menus": "system.menus",
  "system.monitor": "monitor.server",
  "system.notifications": null, // shell chrome (notification bell)
  "system.params": "system.params",
  "system.roles": "system.roles",
  "system.sessions": "monitor.sessions",
  "system.users": "system.users",
  "task.jobs": "ops.jobs",
  "task.schedules": "ops.jobs",
};

const MENU_SEED_GLOBS = [
  "crates/capabilities/forge-admin-system/src/lib.rs",
  "crates/capabilities/forge-admin-task/src/lib.rs",
  "crates/capabilities/forge-admin-storage/src/lib.rs",
  "apps/forge-admin/extensions/forge-admin-orders/src/lib.rs",
  "apps/forge-admin/extensions/forge-admin-crm/src/lib.rs",
];

const violations = [];

function fail(msg) {
  violations.push(msg);
}

function read(rel) {
  const path = join(ROOT, rel);
  if (!existsSync(path)) {
    fail(`missing file: ${rel}`);
    return null;
  }
  return readFileSync(path, "utf8");
}

function walkFiles(dir, out = []) {
  if (!existsSync(dir)) return out;
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    const st = statSync(full);
    if (st.isDirectory()) {
      if (name === "node_modules" || name === "dist" || name === ".git") continue;
      walkFiles(full, out);
    } else {
      out.push(full);
    }
  }
  return out;
}

function extractQuotedKeys(source, patterns) {
  const keys = new Set();
  for (const re of patterns) {
    for (const m of source.matchAll(re)) {
      keys.add(m[1]);
    }
  }
  return keys;
}

function flattenDictKeys(obj, prefix = "", out = []) {
  if (obj === null || typeof obj !== "object" || Array.isArray(obj)) {
    if (prefix) out.push(prefix);
    return out;
  }
  for (const [k, v] of Object.entries(obj)) {
    const next = prefix ? `${prefix}.${k}` : k;
    if (v !== null && typeof v === "object" && !Array.isArray(v)) {
      flattenDictKeys(v, next, out);
    } else {
      out.push(next);
    }
  }
  return out;
}

function parseTsStringObject(source, exportName) {
  // Best-effort: evaluate `const exportName = { ... }` / `export default` object
  // by stripping TypeScript types in a narrow way is hard; instead parse nested
  // keys via a lightweight brace walk of the first top-level object after the name.
  const idx = source.search(
    new RegExp(`(?:const|let|var|export\\s+default)\\s+${exportName}\\b|=\\s*\\{`),
  );
  if (idx < 0) return null;
  const braceStart = source.indexOf("{", idx);
  if (braceStart < 0) return null;
  let depth = 0;
  let end = -1;
  for (let i = braceStart; i < source.length; i++) {
    const ch = source[i];
    if (ch === "{") depth++;
    else if (ch === "}") {
      depth--;
      if (depth === 0) {
        end = i;
        break;
      }
    }
  }
  if (end < 0) return null;
  const body = source.slice(braceStart, end + 1);
  // Convert TS object literal to JSON-ish: quote bare keys, drop trailing commas.
  const jsonish = body
    .replace(/\/\/[^\n]*/g, "")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/([,{]\s*)([A-Za-z_][\w]*)(\s*:)/g, '$1"$2"$3')
    .replace(/,(\s*[}\]])/g, "$1")
    .replace(/'/g, '"');
  try {
    return JSON.parse(jsonish);
  } catch {
    // Fallback: key paths via "key:" occurrences under nested blocks is lossy;
    // collect leaf string assignments `key: "..."`.
    const keys = [];
    const stack = [];
    const lines = body.split("\n");
    for (const line of lines) {
      const open = (line.match(/{/g) || []).length;
      const close = (line.match(/}/g) || []).length;
      const keyMatch = line.match(/^\s*([A-Za-z_][\w]*)\s*:/);
      if (keyMatch && !line.includes("{")) {
        keys.push([...stack, keyMatch[1]].join("."));
      }
      const nestKey = line.match(/^\s*([A-Za-z_][\w]*)\s*:\s*\{/);
      if (nestKey) stack.push(nestKey[1]);
      for (let i = 0; i < open - (nestKey ? 1 : 0); i++) {
        /* ignore anonymous */
      }
      for (let i = 0; i < close; i++) stack.pop();
    }
    return keys;
  }
}

function collectI18nKeys(source) {
  const parsed = parseTsStringObject(source, "en")
    || parseTsStringObject(source, "zh")
    || parseTsStringObject(source, "default");
  if (Array.isArray(parsed)) return parsed;
  if (parsed && typeof parsed === "object") return flattenDictKeys(parsed);
  // Last resort: collect `word: "string"` / `word: 'string'` paths poorly.
  const keys = [];
  const stack = [];
  for (const line of source.split("\n")) {
    const nest = line.match(/^\s*([A-Za-z_][\w]*)\s*:\s*\{/);
    if (nest) {
      stack.push(nest[1]);
      continue;
    }
    const leaf = line.match(/^\s*([A-Za-z_][\w]*)\s*:\s*["'`]/);
    if (leaf) keys.push([...stack, leaf[1]].join("."));
    const closes = (line.match(/}/g) || []).length;
    for (let i = 0; i < closes; i++) stack.pop();
  }
  return keys;
}

function checkSchemaChecksum() {
  const schemaRaw = read("packages/admin-spec/admin-schema.json");
  const generated = read("packages/admin-spec/src/generated.ts");
  if (!schemaRaw || !generated) return null;

  let schema;
  try {
    schema = JSON.parse(schemaRaw);
  } catch (e) {
    fail(`admin-schema.json is not valid JSON: ${e.message}`);
    return null;
  }
  if (!schema.checksum) fail("admin-schema.json missing checksum");
  const m = generated.match(/ADMIN_SCHEMA_CHECKSUM\s*=\s*"([^"]+)"/);
  if (!m) {
    fail("generated.ts missing ADMIN_SCHEMA_CHECKSUM");
  } else if (m[1] !== schema.checksum) {
    fail(
      `checksum mismatch: admin-schema.json=${schema.checksum} generated.ts=${m[1]}`,
    );
  }

  const resourceIds = Array.isArray(schema.resources)
    ? schema.resources.map((r) => r.id)
    : [];
  return { checksum: schema.checksum, resourceIds };
}

function checkShells(schema) {
  const menuKeys = new Set();
  for (const rel of MENU_SEED_GLOBS) {
    const src = read(rel);
    if (!src) continue;
    for (const key of extractQuotedKeys(src, [
      /component_key:\s*Some\(\s*"([^"]+)"/g,
    ])) {
      menuKeys.add(key);
    }
  }
  if (menuKeys.size === 0) {
    fail("no menu component_key seeds found");
  }

  for (const shell of SHELLS) {
    const base = shell.dir;
    const pkg = read(`${base}/package.json`);
    if (!pkg) continue;
    for (const dep of ["@forge/admin-core", "@forge/admin-spec"]) {
      if (!pkg.includes(`"${dep}"`)) {
        fail(`${shell.name} package.json missing ${dep}`);
      }
    }
    if (shell.stack === "react" && !pkg.includes('"@forge/admin-react"')) {
      fail(`${shell.name} package.json missing @forge/admin-react`);
    }
    if (shell.stack === "vue" && !pkg.includes('"@forge/admin-vue"')) {
      fail(`${shell.name} package.json missing @forge/admin-vue`);
    }

    if (existsSync(join(ROOT, base, "src/admin-core"))) {
      fail(`${shell.name} still has local src/admin-core`);
    }
    if (existsSync(join(ROOT, base, "src/admin-vue"))) {
      fail(`${shell.name} still has local src/admin-vue`);
    }

    const manifest = read(`${base}/src/shell/manifest.ts`);
    if (manifest) {
      if (!manifest.includes("ADMIN_SCHEMA_CHECKSUM")) {
        fail(`${shell.name} manifest missing ADMIN_SCHEMA_CHECKSUM`);
      }
      if (!manifest.includes('from "@forge/admin-spec"')) {
        fail(`${shell.name} manifest must import @forge/admin-spec`);
      }
      if (!manifest.includes(`name: "${shell.name}"`)) {
        fail(`${shell.name} manifest name mismatch`);
      }
      if (schema?.checksum && !manifest.includes("schemaChecksum")) {
        fail(`${shell.name} manifest missing schemaChecksum field`);
      }
    }

    const registrySrc = read(`${base}/${shell.registry}`);
    if (!registrySrc) continue;
    const componentKeys = extractQuotedKeys(registrySrc, [
      /^\s*["']([a-z][a-z0-9_.]*)["']\s*:/gm,
      /^\s*([a-z][a-z0-9_]*)\s*:/gm,
    ]);

    for (const key of menuKeys) {
      if (!componentKeys.has(key)) {
        fail(`${shell.name} missing menu component_key "${key}"`);
      }
    }

    if (schema?.resourceIds) {
      for (const id of schema.resourceIds) {
        if (!(id in RESOURCE_COMPONENT_MAP)) {
          fail(`resource "${id}" has no RESOURCE_COMPONENT_MAP entry`);
          continue;
        }
        const mapped = RESOURCE_COMPONENT_MAP[id];
        if (mapped === null) continue;
        if (!componentKeys.has(mapped)) {
          fail(
            `${shell.name} missing component key "${mapped}" for resource "${id}"`,
          );
        }
      }
    }

    // Cross-app import scan
    const srcRoot = join(ROOT, base, "src");
    for (const file of walkFiles(srcRoot)) {
      if (!/\.(ts|tsx|vue|js|jsx)$/.test(file)) continue;
      const text = readFileSync(file, "utf8");
      const rel = relative(ROOT, file).replace(/\\/g, "/");
      if (/apps\/forge-admin\/web[^"'`\s]*['"`]/.test(text) && !rel.includes("shell/manifest")) {
        // Allow package names like forge-admin-web in comments? Flag path-like imports.
        if (
          /from\s+["'][^"']*apps\/forge-admin\/web/.test(text) ||
          /from\s+["']\.\.\/web-/.test(text)
        ) {
          fail(`${rel} appears to import another shell`);
        }
      }
      if (
        /from\s+["']@admin-core["']/.test(text) ||
        /from\s+["'][^"']*src\/admin-core/.test(text) ||
        /from\s+["'][^"']*src\/admin-vue/.test(text)
      ) {
        fail(`${rel} still references local admin-core/admin-vue`);
      }
    }
  }
}

function checkI18nParity() {
  const enSrc = read("packages/admin-core/src/shell/i18n/en-US.ts");
  const zhSrc = read("packages/admin-core/src/shell/i18n/zh-CN.ts");
  if (!enSrc || !zhSrc) return;
  const enKeys = new Set(collectI18nKeys(enSrc));
  const zhKeys = new Set(collectI18nKeys(zhSrc));
  for (const k of enKeys) {
    if (!zhKeys.has(k)) fail(`i18n key missing in zh-CN: ${k}`);
  }
  for (const k of zhKeys) {
    if (!enKeys.has(k)) fail(`i18n key missing in en-US: ${k}`);
  }
}

function checkSdkPackagesPresent() {
  for (const pkg of [
    "packages/admin-spec",
    "packages/admin-core",
    "packages/admin-react",
    "packages/admin-vue",
  ]) {
    if (!existsSync(join(ROOT, pkg, "package.json"))) {
      fail(`missing SDK package: ${pkg}`);
    }
  }
}

const schema = checkSchemaChecksum();
checkSdkPackagesPresent();
checkShells(schema);
checkI18nParity();

const failed = violations.length > 0;
if (expectFail) {
  if (!failed) {
    console.error("EXPECTED FAILURE but check-admin-frontends passed");
    process.exit(1);
  }
  console.log(
    `check-admin-frontends: expected failure confirmed (${violations.length} violation(s))`,
  );
  process.exit(0);
}

if (failed) {
  console.error("ADMIN FRONTENDS violations:");
  for (const v of violations) console.error(`  ${v}`);
  process.exit(1);
}

console.log("ADMIN FRONTENDS OK.");
