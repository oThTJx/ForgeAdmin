#!/usr/bin/env node
/**
 * Forge Admin frontend consistency gate (single product web).
 *
 * Checks schema checksum wiring, menu/component-key coverage, resource→page
 * mapping, page→OpenAPI path coverage, EN/ZH i18n parity, and layered product
 * layout under web/src.
 *
 * Usage:
 *   node scripts/check-admin-frontends.mjs
 *   node scripts/check-admin-frontends.mjs --root scripts/fixtures/admin-frontends-ok
 *   node scripts/check-admin-frontends.mjs --expect-fail --root scripts/fixtures/admin-frontends-missing-key
 */
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { normalizeArtifactBytes } from "../apps/forge-admin/web/scripts/artifact-bytes.mjs";
import { stripCfgFeatureItems } from "../apps/forge-admin/web/scripts/rust-cfg-strip.mjs";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "..");

const args = process.argv.slice(2);
const expectFail = args.includes("--expect-fail");
const rootIdx = args.indexOf("--root");
const ROOT = resolve(
  rootIdx >= 0 && args[rootIdx + 1] ? args[rootIdx + 1] : REPO_ROOT,
);

const WEB = {
  name: "forge-admin-web",
  dir: "apps/forge-admin/web",
  registry: "src/runtime/registry.ts",
};

/** Schema resource id → shell component key (or null = custom / embedded page). */
const RESOURCE_COMPONENT_MAP = {
  activities: "biz.crm.activities",
  contacts: "biz.crm.contacts",
  customers: "biz.crm.customers",
  opportunities: "biz.crm.opportunities",
  products: "biz.crm.products",
  "mall.order": "biz.mall",
  "cms.content": "content.cms",
  "storage.files": "ops.files",
  "system.audit": "monitor.audit",
  "system.depts": "system.depts",
  "system.dict_items": "system.dicts",
  "system.dict_types": "system.dicts",
  "system.login_logs": "monitor.login_logs",
  "system.menus": "system.menus",
  "system.monitor": "monitor.server",
  "system.roles": "system.roles",
  "system.sessions": "monitor.sessions",
  "system.tenants": "system.tenants",
  "system.users": "system.users",
  "task.jobs": "ops.jobs",
  "task.schedules": "ops.jobs",
  "messaging.inbox": "ops.messaging.inbox",
  "messaging.campaigns": "ops.messaging.campaigns",
  "messaging.deliveries": null, // embedded under campaigns for now
  "messaging.templates": "ops.messaging.templates",
  ai_connection: "system.infra.ai.connections",
  ai_model: "system.infra.ai.models",
  ai_route: "system.infra.ai.routes",
  ai_prompt: "system.infra.ai.prompts",
  ai_invocation: "system.infra.ai.invocations",
  ai_usage: "system.infra.ai.usage",
  ai_budget_policy: "system.infra.ai.budgets",
  ai_rate_limit_policy: "system.infra.ai.routes",
};

/** Menu seed sources: `feature` gates sources compiled only in that SKU feature set. */
const MENU_SEED_SOURCES = [
  {
    path: "crates/modules/platform/forge-module-system/src/lib.rs",
    feature: "module-console",
    cfgFeature: "platform-console",
  },
  { path: "crates/modules/platform/forge-module-task/src/lib.rs" },
  { path: "crates/modules/platform/forge-module-storage/src/lib.rs" },
  { path: "crates/modules/platform/forge-module-messaging/src/lib.rs" },
  {
    path: "crates/modules/hosted/forge-module-messaging-business/src/lib.rs",
    feature: "module-messaging-business",
  },
  { path: "crates/modules/app/forge-module-crm/src/lib.rs", feature: "crm" },
  { path: "crates/modules/hosted/forge-module-integrations/src/lib.rs" },
  {
    path: "crates/modules/hosted/forge-module-payment/src/lib.rs",
    feature: "module-payment",
  },
  {
    path: "crates/modules/hosted/forge-module-distribution/src/lib.rs",
    feature: "module-distribution",
  },
  { path: "crates/modules/app/forge-module-mall/src/lib.rs", feature: "module-mall" },
  { path: "crates/modules/app/forge-module-cms/src/lib.rs", feature: "module-cms" },
  {
    path: "crates/modules/internal/forge-module-case-analysis/src/lib.rs",
    feature: "module-case-analysis",
  },
  { path: "crates/modules/platform/forge-module-member/src/lib.rs", feature: "member" },
  {
    path: "crates/modules/hosted/forge-module-ai/src/catalog.rs",
    feature: "module-ai",
  },
  { path: "crates/modules/platform/forge-module-settings/src/lib.rs" },
];

/** Registry keys that are shell-owned (not MenuContribution seeds). */
const SHELL_ONLY_KEYS = new Set([
  "dashboard",
  "profile",
  "ops.assistant",
  "ops.kb",
  "ops.mcp",
  "ops.runs",
  "member.users",
]);

/**
 * Task 35 / C12: every operator page must link to at least one documented OpenAPI
 * path prefix (from `openapi/*.rs` string literals). Feature-gated keys are
 * checked only when present in the registry / schema map.
 */
const PAGE_OPENAPI_PREFIXES = {
  dashboard: ["/admin/dashboard"],
  profile: ["/auth/mfa/status", "/admin/security/status"],
  "system.tenants": ["/admin/tenants"],
  "system.apps": ["/admin/app-catalog"],
  "system.users": ["/admin/users"],
  "system.roles": ["/admin/roles"],
  "system.menus": ["/admin/menus"],
  "system.depts": ["/admin/depts"],
  "system.dicts": ["/admin/dict-types", "/admin/dict-items"],
  "system.products": ["/admin/product-catalog"],
  "settings.general": ["/admin/settings"],
  "settings.deployment": ["/admin/settings"],
  "monitor.audit": ["/admin/audit"],
  "monitor.login_logs": ["/admin/login-logs"],
  "monitor.sessions": ["/admin/sessions"],
  "monitor.server": ["/admin/system/monitor"],
  "ops.jobs": ["/admin/jobs", "/admin/job-schedules"],
  "ops.files": ["/admin/files"],
  "ops.messaging.inbox": ["/admin/messaging/inbox"],
  "ops.messaging.campaigns": ["/admin/messaging/campaigns"],
  "ops.messaging.deliveries": ["/admin/messaging/deliveries"],
  "ops.messaging.suppressions": ["/admin/messaging/suppressions"],
  "ops.messaging.templates": ["/admin/messaging/templates"],
  "ops.messaging.business": ["/admin/messaging-business"],
  "system.infra.messaging_business": ["/admin/messaging-business"],
  "ops.assistant": [
    "/admin/assistant/conversations/{conversation_id}/turns",
    "/admin/assistant/conversations/{conversation_id}",
    "/admin/assistant/runs/{run_id}/events",
  ],
  "ops.kb": ["/admin/kb/status"],
  "ops.mcp": ["/admin/mcp/tools"],
  "ops.runs": ["/admin/runs"],
  "member.users": ["/admin/members"],
  // Landing shell (no dedicated API); ties to the shared dashboard surface.
  "biz.crm.workbench": ["/admin/dashboard"],
  "biz.crm.customers": ["/admin/customers"],
  "biz.crm.contacts": ["/admin/contacts"],
  "biz.crm.opportunities": ["/admin/opportunities"],
  "biz.crm.activities": ["/admin/activities"],
  "biz.crm.products": ["/admin/products"],
  "biz.mall": ["/admin/mall"],
  "content.cms": ["/admin/cms"],
  "biz.distribution": ["/admin/distribution"],
  "system.infra.ai.overview": ["/admin/ai/overview"],
  "system.infra.ai.connections": ["/admin/ai/connections"],
  "system.infra.ai.models": ["/admin/ai/models"],
  "system.infra.ai.routes": ["/admin/ai/routes"],
  "system.infra.ai.budgets": ["/admin/ai/budget-policies"],
  "system.infra.ai.prompts": ["/admin/ai/prompts"],
  "system.infra.ai.invocations": ["/admin/ai/invocations"],
  "system.infra.ai.usage": ["/admin/ai/usage"],
  "system.infra.channels": ["/admin/integrations"],
  "system.infra.mail": ["/admin/integrations"],
  "system.infra.sms": ["/admin/integrations"],
  "system.infra.storage": ["/admin/integrations"],
  "system.infra.payment": [
    "/admin/integration-applications",
    "/admin/payment-bindings",
    "/admin/payment-methods",
  ],
  "system.infra.payment.operations": [
    "/admin/payment-attempts",
    "/admin/payment-notifications",
    "/admin/payment-refunds",
  ],
};

const OPENAPI_DIR = "apps/forge-admin/server/src/openapi";

const SCHEMA_JSON = "apps/forge-admin/web/src/spec/admin-schema.json";
const SCHEMA_GENERATED = "apps/forge-admin/web/src/spec/generated.ts";
const ACTIVE_KEYS = "apps/forge-admin/web/src/spec/active-keys.ts";
const BUNDLED_PAGES = "apps/forge-admin/web/src/runtime/bundled-pages.ts";
const I18N_EN_DIR = "apps/forge-admin/web/src/core/i18n/locales/en";
const I18N_ZH_DIR = "apps/forge-admin/web/src/core/i18n/locales/zh";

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

function hasTrackedContent(rel) {
  try {
    return execFileSync("git", ["ls-files", "--", rel], {
      cwd: ROOT,
      encoding: "utf8",
    }).trim().length > 0;
  } catch {
    return true;
  }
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

const CONSOLE_KEYS = [
  "system.apps",
  "system.menus",
  "system.products",
  "system.tenants",
];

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

/** Find `{...}` for `const en|zh = {` while ignoring braces inside strings. */
function extractTsObjectBody(source, exportName) {
  const idx = source.search(
    new RegExp(`(?:const|let|var|export\\s+default)\\s+${exportName}\\b`),
  );
  if (idx < 0) return null;
  const braceStart = source.indexOf("{", idx);
  if (braceStart < 0) return null;
  let depth = 0;
  let end = -1;
  let inStr = false;
  let strQ = "";
  let esc = false;
  for (let i = braceStart; i < source.length; i++) {
    const ch = source[i];
    if (inStr) {
      if (esc) {
        esc = false;
        continue;
      }
      if (ch === "\\") {
        esc = true;
        continue;
      }
      if (ch === strQ) inStr = false;
      continue;
    }
    if (ch === '"' || ch === "'" || ch === "`") {
      inStr = true;
      strQ = ch;
      continue;
    }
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
  return source.slice(braceStart, end + 1);
}

/** Collect dotted i18n keys from a TS object literal (string-aware). */
function collectKeysFromObjectBody(body) {
  const keys = [];
  const stack = [];
  let inStr = false;
  let strQ = "";
  let esc = false;
  let lineStart = 0;
  for (let i = 0; i <= body.length; i++) {
    const ch = i < body.length ? body[i] : "\n";
    if (inStr) {
      if (esc) {
        esc = false;
        continue;
      }
      if (ch === "\\") {
        esc = true;
        continue;
      }
      if (ch === strQ) inStr = false;
      continue;
    }
    if (ch === '"' || ch === "'" || ch === "`") {
      inStr = true;
      strQ = ch;
      continue;
    }
    if (ch === "\n" || i === body.length) {
      const line = body.slice(lineStart, i);
      lineStart = i + 1;
      const nest = line.match(/^\s*([A-Za-z_][\w]*)\s*:\s*\{/);
      if (nest) {
        stack.push(nest[1]);
        continue;
      }
      const leaf = line.match(/^\s*([A-Za-z_][\w]*)\s*:/);
      if (leaf && !/^\s*[A-Za-z_][\w]*\s*:\s*\{/.test(line)) {
        keys.push([...stack, leaf[1]].join("."));
      }
      const closes = (line.match(/}/g) || []).length;
      for (let c = 0; c < closes; c++) stack.pop();
    }
  }
  return keys;
}

function collectI18nKeys(source) {
  for (const name of ["en", "zh", "default"]) {
    const body = extractTsObjectBody(source, name);
    if (!body) continue;
    // Prefer JSON when the object is plain enough; fall back to line walk.
    const jsonish = body
      .replace(/\/\/[^\n]*/g, "")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/([,{]\s*)([A-Za-z_][\w]*)(\s*:)/g, '$1"$2"$3')
      .replace(/,(\s*[}\]])/g, "$1");
    // Do not globally rewrite apostrophes — they break contractions inside strings.
    try {
      const parsed = JSON.parse(jsonish);
      if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
        return flattenDictKeys(parsed);
      }
    } catch {
      /* use line walk */
    }
    return collectKeysFromObjectBody(body);
  }
  return collectKeysFromObjectBody(source);
}

function checkProductLayout() {
  for (const rel of [
    "apps/forge-admin/web/package.json",
    "apps/forge-admin/web/src/spec/index.ts",
    "apps/forge-admin/web/src/core/index.ts",
    SCHEMA_JSON,
    SCHEMA_GENERATED,
  ]) {
    if (!existsSync(join(ROOT, rel))) {
      fail(`missing product path: ${rel}`);
    }
  }
  if (existsSync(join(ROOT, "packages")) && hasTrackedContent("packages")) {
    fail("tracked root packages/ must not exist; Admin frontend lives under apps/forge-admin/web");
  }
  for (const legacy of [
    "apps/forge-admin/web-shadcn",
    "apps/forge-admin/web-vben",
    "apps/forge-admin/web-soybean",
    "apps/forge-admin/web-tailadmin",
  ]) {
    if (existsSync(join(ROOT, legacy)) && hasTrackedContent(legacy)) {
      fail(`tracked legacy multi-shell path must not exist: ${legacy}`);
    }
  }
}

function checkBundledPages() {
  const bundledSrc = read(BUNDLED_PAGES);
  const activeKeysSrc = read(ACTIVE_KEYS);
  if (!bundledSrc || !activeKeysSrc) return;

  if (!bundledSrc.includes("GENERATED")) {
    fail(`${BUNDLED_PAGES} missing GENERATED header`);
  }

  const bundledKeys = extractQuotedKeys(bundledSrc, [
    /^\s*"([a-z][a-z0-9_.]*)"\s*:/gm,
  ]);
  const activeKeys = extractQuotedKeys(activeKeysSrc, [
    /^\s*"([a-z][a-z0-9_.]*)",/gm,
  ]);

  for (const key of activeKeys) {
    if (!bundledKeys.has(key)) {
      fail(`bundled-pages missing active key "${key}"`);
    }
  }
  for (const key of bundledKeys) {
    if (!activeKeys.has(key)) {
      fail(`bundled-pages has unexpected key "${key}" (not in active-keys)`);
    }
  }
}

function checkSchemaChecksum() {
  const schemaRaw = read(SCHEMA_JSON);
  const generated = read(SCHEMA_GENERATED);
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
  const hash = generated.match(/ADMIN_SCHEMA_SHA256\s*=\s*"([^"]+)"/);
  if (!hash) {
    fail("generated.ts missing ADMIN_SCHEMA_SHA256");
  } else {
    const actual = createHash("sha256")
      .update(normalizeArtifactBytes(schemaRaw))
      .digest("hex");
    if (actual !== hash[1]) {
      fail(
        `artifact hash mismatch: admin-schema.json=${actual} generated.ts=${hash[1]}`,
      );
    }
  }

  const resourceIds = Array.isArray(schema.resources)
    ? schema.resources.map((r) => r.id)
    : [];
  const compiledFeatures = Array.isArray(schema.compiled_features)
    ? schema.compiled_features
    : null;
  const compiledModules = Array.isArray(schema.compiled_modules)
    ? schema.compiled_modules
    : null;
  if (!compiledFeatures || !compiledModules) {
    fail(
      "admin-schema.json missing compiled_features/compiled_modules SKU signal (export with export-admin-schema)",
    );
  }
  return {
    checksum: schema.checksum,
    resourceIds,
    compiledFeatures,
    compiledModules,
  };
}

function checkWeb(schema) {
  const compiledFeatures = schema?.compiledFeatures ?? null;
  const menuKeys = new Set();
  for (const source of MENU_SEED_SOURCES) {
    const featureEnabled =
      !source.feature ||
      !compiledFeatures ||
      compiledFeatures.includes(source.feature);
    // Whole-file feature sources are compiled out of the SKU; cfg-gated items
    // (system console seeds) keep scanning the file with the gated blocks removed.
    if (!featureEnabled && !source.cfgFeature) {
      continue;
    }
    let src = read(source.path);
    if (!src) continue;
    if (source.cfgFeature && compiledFeatures && !featureEnabled) {
      src = stripCfgFeatureItems(src, source.cfgFeature);
    }
    for (const key of extractQuotedKeys(src, [
      /component_key:\s*Some\(\s*"([^"]+)"/g,
      /COMPONENT_KEY\s*(?::\s*&(?:'static\s+)?str)?\s*=\s*"([^"]+)"/g,
    ])) {
      menuKeys.add(key);
    }
  }
  if (menuKeys.size === 0) {
    fail("no menu component_key seeds found");
  }

  const base = WEB.dir;
  const pkg = read(`${base}/package.json`);
  if (pkg) {
    for (const dep of ["@forge/admin-core", "@forge/admin-spec", "@forge/admin-react", "@forge/admin-vue"]) {
      if (pkg.includes(`"${dep}"`)) {
        fail(`${WEB.name} must not depend on workspace package ${dep}`);
      }
    }
  }

  if (existsSync(join(ROOT, base, "src/admin-core"))) {
    fail(`${WEB.name} still has legacy src/admin-core`);
  }
  if (existsSync(join(ROOT, base, "src/admin-vue"))) {
    fail(`${WEB.name} still has legacy src/admin-vue`);
  }

  const manifest = read(`${base}/src/runtime/manifest.ts`);
  if (manifest) {
    if (!manifest.includes("ADMIN_SCHEMA_CHECKSUM")) {
      fail(`${WEB.name} manifest missing ADMIN_SCHEMA_CHECKSUM`);
    }
    if (
      !manifest.includes('from "@/spec/checksum"') &&
      !manifest.includes('from "@/spec"')
    ) {
      fail(`${WEB.name} manifest must import checksum from "@/spec/checksum"`);
    }
    if (!manifest.includes(`name: "${WEB.name}"`)) {
      fail(`${WEB.name} manifest name mismatch`);
    }
    if (schema?.checksum && !manifest.includes("schemaChecksum")) {
      fail(`${WEB.name} manifest missing schemaChecksum field`);
    }
  }

  const registrySrc = read(`${base}/${WEB.registry}`);
  if (!registrySrc) return;
  // The registry imports the generated bundled-pages manifest (no
  // import.meta.glob discovery). `active-keys.ts` is the generated truth for
  // what this SKU activates; the module tree says what is declared.
  const activeKeysSrc = read(`${base}/src/spec/active-keys.ts`) ?? "";
  const activeComponentKeys = extractQuotedKeys(activeKeysSrc, [/^\s*"([a-z][a-z0-9_.]*)",/gm]);
  const declaredComponentKeys = new Set();
  {
    const root = join(ROOT, base, "src/modules");
    const walk = (dir) => {
      if (!existsSync(dir)) return;
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const target = join(dir, entry.name);
        if (entry.isDirectory()) walk(target);
        else if (entry.name === "meta.ts") {
          const metaSrc = readFileSync(target, "utf8");
          const key = metaSrc.match(/key:\s*"([a-z][a-z0-9_.]*)"/)?.[1];
          if (key) declaredComponentKeys.add(key);
        }
      }
    };
    walk(root);
  }
  const componentKeys = activeComponentKeys;

  /** Feature-gated menus may be absent from the base registry (strip matrix). */
  const FEATURE_GATED_KEYS = new Set([
    "biz.mall",
    "content.cms",
    "biz.distribution",
    "biz.distribution.commission",
    "member.users",
  ]);
  const schemaMappedKeys = new Set();
  if (schema?.resourceIds) {
    for (const id of schema.resourceIds) {
      if (!(id in RESOURCE_COMPONENT_MAP)) {
        fail(`resource "${id}" has no RESOURCE_COMPONENT_MAP entry`);
        continue;
      }
      const mapped = RESOURCE_COMPONENT_MAP[id];
      if (mapped === null) continue;
      schemaMappedKeys.add(mapped);
      if (!componentKeys.has(mapped)) {
        fail(
          `${WEB.name} missing component key "${mapped}" for resource "${id}"`,
        );
      }
    }
  }

  for (const key of menuKeys) {
    if (FEATURE_GATED_KEYS.has(key) && !schemaMappedKeys.has(key)) {
      continue;
    }
    if (!componentKeys.has(key)) {
      fail(`${WEB.name} missing menu component_key "${key}"`);
    }
  }

  // Orphan registry keys: in registry but never seeded and not shell-owned.
  for (const key of componentKeys) {
    if (SHELL_ONLY_KEYS.has(key)) continue;
    if (menuKeys.has(key)) continue;
    if (schemaMappedKeys.has(key)) continue;
    fail(`${WEB.name} orphan registry key "${key}" (no menu seed / schema map)`);
  }

  // src/pages is retired; pages live under src/modules/**/page.tsx.
  // Layer direction is enforced by dependency-cruiser (`pnpm run check:layers`).
  if (existsSync(join(ROOT, base, "src/pages")) && hasTrackedContent(`${base}/src/pages`)) {
    fail(`${WEB.name} must not keep tracked src/pages; move pages into src/modules`);
  }

  const srcRoot = join(ROOT, base, "src");
  for (const file of walkFiles(srcRoot)) {
    if (!/\.(ts|tsx|vue|js|jsx)$/.test(file)) continue;
    const text = readFileSync(file, "utf8");
    const rel = relative(ROOT, file).replace(/\\/g, "/");
    if (
      /from\s+["']@forge\/admin-(spec|core|react|vue)["']/.test(text)
    ) {
      fail(`${rel} still imports @forge/admin-* workspace packages`);
    }
    if (
      /from\s+["']@admin-core["']/.test(text) ||
      /from\s+["'][^"']*src\/admin-core/.test(text) ||
      /from\s+["'][^"']*src\/admin-vue/.test(text)
    ) {
      fail(`${rel} still references local admin-core/admin-vue`);
    }
  }

  return { componentKeys, schemaMappedKeys };
}

function collectLocaleDirKeys(dirRel) {
  const dir = join(ROOT, dirRel);
  if (!existsSync(dir)) {
    fail(`missing i18n locale dir: ${dirRel}`);
    return new Set();
  }
  const keys = new Set();
  for (const name of readdirSync(dir).sort()) {
    if (!name.endsWith(".ts")) continue;
    const domain = name.replace(/\.ts$/, "");
    const src = readFileSync(join(dir, name), "utf8");
    const body = extractTsObjectBody(src, domain);
    const found = body
      ? (() => {
          const jsonish = body
            .replace(/\/\/[^\n]*/g, "")
            .replace(/\/\*[\s\S]*?\*\//g, "")
            .replace(/([,{]\s*)([A-Za-z_][\w]*)(\s*:)/g, '$1"$2"$3')
            .replace(/,(\s*[}\]])/g, "$1");
          try {
            const parsed = JSON.parse(`{${jsonish}}`);
            if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
              return flattenDictKeys(parsed);
            }
          } catch {
            /* line walk */
          }
          return collectKeysFromObjectBody(body);
        })()
      : collectI18nKeys(src);
    for (const key of found) keys.add(key);
  }
  return keys;
}

function checkI18nParity() {
  // Domain files under locales/{en,zh}/*.ts are merged first, then compared.
  // Spreads in locales/index.ts are invisible to source scans, so directory
  // merge is the only correct parity gate after the Task 28 split.
  const enKeys = collectLocaleDirKeys(I18N_EN_DIR);
  const zhKeys = collectLocaleDirKeys(I18N_ZH_DIR);
  if (!enKeys.size || !zhKeys.size) return;
  for (const k of enKeys) {
    if (!zhKeys.has(k)) fail(`i18n key missing in zh-CN: ${k}`);
  }
  for (const k of zhKeys) {
    if (!enKeys.has(k)) fail(`i18n key missing in en-US: ${k}`);
  }
}

/** Paths documented under `openapi/*.rs` shards (string literals; includes cfg-gated ops). */
function extractOpenApiPaths(source) {
  const paths = new Set();
  for (const m of source.matchAll(/"(\/(?:admin|auth|ready|health|metrics|realtime|member|mcp|webhooks|assistant|docs)[^"]*)"/g)) {
    paths.add(m[1]);
  }
  return paths;
}

function listRsFiles(dir) {
  const out = [];
  for (const name of readdirSync(dir).sort()) {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) {
      out.push(...listRsFiles(full));
    } else if (name.endsWith(".rs")) {
      out.push(full);
    }
  }
  return out;
}

function readOpenApiShards() {
  const dir = join(ROOT, OPENAPI_DIR);
  if (!existsSync(dir)) {
    fail(`missing OpenAPI shard dir: ${OPENAPI_DIR}`);
    return null;
  }
  const files = listRsFiles(dir);
  if (files.length === 0) {
    fail(`no OpenAPI shards in ${OPENAPI_DIR}`);
    return null;
  }
  return files.map((full) => readFileSync(full, "utf8")).join("\n");
}

function pathCovered(documented, prefix, opts = {}) {
  for (const p of documented) {
    if (p === prefix || p.startsWith(`${prefix}/`) || p.startsWith(`${prefix}{`)) {
      return true;
    }
  }
  // Only AdminResourceSpec CRUD pages may rely on the `/admin/{resource}` helper
  // template (concrete ids are formatted at runtime from specs).
  if (
    opts.allowResourceTemplate &&
    prefix.startsWith("/admin/") &&
    documented.has("/admin/{resource}")
  ) {
    return true;
  }
  return false;
}

/**
 * Assert each registry page has ≥1 OpenAPI path prefix (Task 35 / C12).
 * Skips feature-gated keys absent from the current schema map.
 */
function checkPageOpenApiMatrix(schema, componentKeys, schemaMappedKeys) {
  const catalogSrc = readOpenApiShards();
  if (!catalogSrc) return;
  const documented = extractOpenApiPaths(catalogSrc);
  if (documented.size === 0) {
    fail(`no OpenAPI path literals found under ${OPENAPI_DIR}`);
    return;
  }

  const FEATURE_GATED_KEYS = new Set([
    "biz.mall",
    "content.cms",
    "biz.distribution",
    "biz.distribution.commission",
    "member.users",
  ]);
  const OPTIONAL_SHELL_KEYS = new Set([
    "ops.assistant",
    "ops.kb",
    "ops.mcp",
    "ops.runs",
    "member.users",
  ]);

  const crudComponentKeys = new Set(
    Object.values(RESOURCE_COMPONENT_MAP).filter((v) => typeof v === "string"),
  );

  for (const [key, prefixes] of Object.entries(PAGE_OPENAPI_PREFIXES)) {
    if (FEATURE_GATED_KEYS.has(key) && !schemaMappedKeys.has(key) && !componentKeys.has(key)) {
      continue;
    }
    if (OPTIONAL_SHELL_KEYS.has(key) && !componentKeys.has(key)) {
      continue;
    }
    if (!componentKeys.has(key) && !SHELL_ONLY_KEYS.has(key)) {
      // Not in this product web registry — skip (fixtures / strip builds).
      continue;
    }
    if (!componentKeys.has(key) && SHELL_ONLY_KEYS.has(key)) {
      // Shell keys must appear in registry when present in PAGE_OPENAPI_PREFIXES.
      fail(`page→OpenAPI: shell key "${key}" missing from registry`);
      continue;
    }
    const allowResourceTemplate = crudComponentKeys.has(key);
    const ok = prefixes.some((prefix) =>
      pathCovered(documented, prefix, { allowResourceTemplate }),
    );
    if (!ok) {
      fail(
        `page→OpenAPI: "${key}" has no documented path among ${JSON.stringify(prefixes)}`,
      );
    }
  }

  // Registry keys must be listed in the matrix (no silent operator surfaces).
  for (const key of componentKeys) {
    if (!(key in PAGE_OPENAPI_PREFIXES)) {
      fail(`page→OpenAPI: registry key "${key}" missing from PAGE_OPENAPI_PREFIXES`);
    }
  }

  // Touch schema so callers that pass it stay lint-clean.
  void schema;
}

/**
 * Product SKU builds compile the console out: no console keys in active-keys
 * and no modules/console/** meta import in the generated bundled-pages
 * manifest. Platform builds keep all four console keys.
 */
function checkConsoleSkuMinimality(componentKeys, schema) {
  const active = new Set(componentKeys ?? []);
  let consoleEnabled;
  if (Array.isArray(schema?.compiledFeatures)) {
    consoleEnabled = schema.compiledFeatures.includes("module-console");
  } else if (Array.isArray(schema?.resourceIds)) {
    consoleEnabled =
      schema.resourceIds.includes("system.tenants") &&
      schema.resourceIds.includes("system.menus");
  } else {
    return;
  }

  if (consoleEnabled) {
    for (const key of CONSOLE_KEYS) {
      if (!active.has(key)) {
        fail(`console build active-keys missing console key "${key}"`);
      }
    }
    return;
  }

  for (const key of CONSOLE_KEYS) {
    if (active.has(key)) {
      fail(`product SKU active-keys includes console key "${key}"`);
    }
  }
  const bundledSrc = read(BUNDLED_PAGES);
  if (bundledSrc) {
    const consoleImports = [
      ...bundledSrc.matchAll(/from\s+"(\.\.\/modules\/console\/[^"]+)"/g),
    ].map((m) => m[1]);
    const consoleKeys = extractQuotedKeys(bundledSrc, [
      /^\s*"(system\.(?:apps|menus|products|tenants))"\s*:/gm,
    ]);
    if (consoleImports.length || consoleKeys.size) {
      fail(
        `product SKU bundled-pages bundles console pages: ${[
          ...consoleImports,
          ...consoleKeys,
        ].join(", ")}`,
      );
    }
  }
}

checkProductLayout();
const schema = checkSchemaChecksum();
checkBundledPages();
const webResult = checkWeb(schema);
checkPageOpenApiMatrix(
  schema,
  webResult?.componentKeys ?? new Set(),
  webResult?.schemaMappedKeys ?? new Set(),
);
checkConsoleSkuMinimality(webResult?.componentKeys, schema);
checkI18nParity();

if (!expectFail) {
  try {
    execFileSync(process.execPath, [join(REPO_ROOT, "scripts/check-menu-icons.mjs")], {
      cwd: REPO_ROOT,
      stdio: "inherit",
    });
  } catch {
    fail("check-menu-icons.mjs failed");
  }
}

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
