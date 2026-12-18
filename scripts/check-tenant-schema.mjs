#!/usr/bin/env node
/**
 * MT1+ tenant schema gate (ADR-031).
 *
 * Host baseline must declare membership / session binding / platform admin /
 * login-log tenant columns, reject empty-string tenant sentinels on those
 * tables, and keep the global-table allowlist explicit.
 *
 * The frozen baseline carries the terminal `is_super_admin` column name; there
 * is no rename migration any more, so the plan must register the baseline only.
 *
 * MT3 extends this to module baselines + RLS. Fail closed on drift.
 */
import { readFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const HOST_BASELINE = join(
  ROOT,
  "apps/forge-admin/server/src/database/migrations/0001_baseline.sql",
);
const HOST_SCHEMA_PLAN = join(
  ROOT,
  "apps/forge-admin/server/src/database/schema.rs",
);
const SYSTEM_BASELINE = join(
  ROOT,
  "crates/modules/platform/forge-module-system/src/migrations/0001_baseline.sql",
);
const RLS_POLICY_SQL = join(
  ROOT,
  "apps/forge-admin/server/src/database/rls/migrations/0001_policies.sql",
);
const RLS_REQUIRED_SNIPPETS = [
  { name: "product-scope select policy", re: /app\.tenant_product_id/ },
  { name: "data_scope tenant_product branch", re: /data_scope = ''tenant_product''/ },
  { name: "forge_settings scope tenant_product branch", re: /scope = ''tenant_product''/ },
  { name: "job queue tables exempt from tenant RLS", re: /'forge_jobs','forge_jobs_dead'/ },
];

/** Tables that may omit `tenant_id` (global / registry / ledger). */
const GLOBAL_TABLE_ALLOWLIST = new Set([
  "agent_run",
  "agent_run_step",
  "forge_activation_outbox",
  "forge_activation_tickets",
  "forge_api_keys",
  "forge_audit",
  "forge_captchas",
  "forge_dict_items",
  "forge_dict_types",
  "forge_idempotency_keys",
  "forge_job_runs",
  "forge_job_schedules",
  "forge_jobs",
  "forge_jobs_dead",
  "forge_login_attempts",
  "forge_login_logs",
  "forge_menus",
  "forge_mfa_pending",
  "forge_notifications",
  "forge_outbox",
  "forge_roles",
  "forge_saved_views",
  "forge_schema_migration_attempts",
  "forge_schema_migrations",
  "forge_seed_history",
  "forge_sessions",
  "forge_tenants",
  "forge_user_extras",
  "forge_user_mfa",
  "forge_users",
  "forge_webauthn_credentials",
  "forge_webhook_deliveries",
]);

/**
 * Host-baseline tables that legitimately carry `tenant_product_id` without
 * being TenantProduct business data: session binding and async envelopes.
 */
const HOST_PRODUCT_COLUMN_ALLOWLIST = new Set([
  "forge_sessions",
  "forge_jobs",
  "forge_jobs_dead",
  "forge_outbox",
]);

// Module baseline tables that carry a config scope column instead of the
// product business-data contract (three explicit scopes, nullable instance).
const CONFIG_SCOPE_BASELINES = [
  "crates/modules/platform/forge-module-settings/src/migrations/0001_baseline.sql",
  "crates/modules/hosted/forge-module-integrations/src/migrations/0001_baseline.sql",
  "crates/modules/hosted/forge-module-ai/src/migrations/0001_baseline.sql",
  "crates/modules/hosted/forge-module-messaging-business/src/migrations/0001_baseline.sql",
  "crates/modules/hosted/forge-module-payment/src/migrations/0001_baseline.sql",
];

const REQUIRED_SNIPPETS = [
  {
    name: "forge_user_tenants table",
    re: /CREATE TABLE public\.forge_user_tenants\s*\(/i,
  },
  {
    name: "forge_user_tenants domain key (user_id, scope, tenant_id)",
    re: /forge_user_tenants_domain_key ON public\.forge_user_tenants USING btree \(user_id, scope, tenant_id\) NULLS NOT DISTINCT/i,
  },
  {
    name: "forge_user_tenants tenant index",
    re: /CREATE INDEX forge_user_tenants_tenant_idx/i,
  },
  {
    name: "forge_user_tenants scope/tenant CHECK",
    re: /forge_user_tenants_scope_tenant_check CHECK/i,
  },
  {
    name: "forge_roles domain key (scope, tenant_id, name)",
    re: /forge_roles_domain_name_key ON public\.forge_roles USING btree \(scope, tenant_id, name\) NULLS NOT DISTINCT/i,
  },
  {
    name: "forge_sessions binding_kind",
    re: /CREATE TABLE public\.forge_sessions[\s\S]*?binding_kind text/i,
  },
  {
    name: "forge_sessions binding CHECK",
    re: /forge_sessions_binding_check CHECK/i,
  },
  {
    name: "forge_sessions tenant_product_id",
    re: /CREATE TABLE public\.forge_sessions[\s\S]*?tenant_product_id text/i,
  },
  {
    name: "forge_users is_super_admin",
    re: /CREATE TABLE public\.forge_users[\s\S]*?is_super_admin boolean DEFAULT false NOT NULL/i,
  },
  {
    name: "forge_login_logs tenant_id",
    re: /CREATE TABLE public\.forge_login_logs[\s\S]*?tenant_id text/i,
  },
  {
    name: "forge_login_logs attempted_tenant_id",
    re: /CREATE TABLE public\.forge_login_logs[\s\S]*?attempted_tenant_id text/i,
  },
];

const PRODUCT_BASELINES = [
  { path: "crates/modules/app/forge-module-cms/src/migrations/0001_baseline.sql", all: true },
  { path: "crates/modules/app/forge-module-crm/src/migrations/0001_baseline.sql", all: true },
  { path: "crates/modules/app/forge-module-mall/src/migrations/0001_baseline.sql", all: true },
  { path: "crates/modules/hosted/forge-module-distribution/src/migrations/0001_baseline.sql", all: true },
  {
    path: "crates/modules/hosted/forge-module-payment/src/migrations/0001_baseline.sql",
    tables: ["payment_attempts", "payment_notifications", "payment_refunds", "payment_rate_limits"],
  },
  {
    path: "crates/modules/hosted/forge-module-ai/src/migrations/0001_baseline.sql",
    tables: [
      "forge_ai_invocation",
      "forge_ai_attempt",
      "forge_ai_media_job",
      "forge_ai_usage_daily",
      "forge_ai_budget_ledger",
      "forge_ai_budget_reservation",
      "forge_ai_budget_alert_event",
    ],
  },
];

const violations = [];

function fail(msg) {
  violations.push(msg);
}

/**
 * The frozen baseline carries the terminal column name; there is no rename
 * migration any more, so the plan must register exactly the baseline.
 */
function checkTerminalColumnName() {
  // Frozen at the 2026-12-17 pre-release reset: the terminal column name is part
  // of the v1 baseline; there is no rename migration any more.
  if (!existsSync(HOST_SCHEMA_PLAN)) {
    fail(`missing host schema plan: ${HOST_SCHEMA_PLAN}`);
    return;
  }
  const plan = readFileSync(HOST_SCHEMA_PLAN, "utf8");
  const start = plan.indexOf("fn host_migrations");
  if (start === -1) {
    fail("host_migrations() not found in database/schema.rs");
    return;
  }
  const end = plan.indexOf(String.fromCharCode(10) + "}", start);
  const body = end === -1 ? plan.slice(start) : plan.slice(start, end);
  if (!/schema-baseline/.test(body)) {
    fail("host_migrations() does not register the schema baseline");
  }
  if (/user-super-admin|session-product/.test(body)) {
    fail("host_migrations() still replays a folded host version");
  }
}

function extractCreateTables(sql) {
  const tables = new Map();
  const re = /CREATE TABLE public\.([a-z0-9_]+)\s*\(([\s\S]*?)\);/gi;
  let m;
  while ((m = re.exec(sql))) {
    tables.set(m[1], m[2]);
  }
  return tables;
}

function hasTenantIdColumn(body) {
  return /^\s*tenant_id\s+text\b/im.test(body);
}

function emptyStringTenantDefault(body) {
  return /tenant_id\s+text[^,\n]*DEFAULT\s+''/i.test(body)
    || /CHECK\s*\([^)]*tenant_id\s*=\s*''/i.test(body);
}

function main() {
  if (!existsSync(HOST_BASELINE)) {
    fail(`missing host baseline: ${HOST_BASELINE}`);
    report();
    return;
  }
  const sql = readFileSync(HOST_BASELINE, "utf8");

  for (const item of REQUIRED_SNIPPETS) {
    if (!item.re.test(sql)) {
      fail(`host baseline missing: ${item.name}`);
    }
  }

  checkTerminalColumnName();

  if (!existsSync(SYSTEM_BASELINE)) {
    fail(`missing system baseline: ${SYSTEM_BASELINE}`);
  } else {
    const systemSql = readFileSync(SYSTEM_BASELINE, "utf8");
    if (!/CREATE TABLE public\.forge_tenant_product_instances\s*\(/i.test(systemSql)) {
      fail("system baseline missing forge_tenant_product_instances");
    }
    if (/CREATE TABLE public\.forge_tenant_products\s*\(/i.test(systemSql)) {
      fail("system baseline still declares legacy forge_tenant_products");
    }
    if (!/forge_tenant_product_instances_tenant_product_key UNIQUE \(tenant_id, product_id\)/i.test(systemSql)) {
      fail("forge_tenant_product_instances missing (tenant_id, product_id) unique key");
    }
  }

  if (!existsSync(RLS_POLICY_SQL)) {
    fail(`missing RLS policy migration: ${RLS_POLICY_SQL}`);
  } else {
    const rlsSql = readFileSync(RLS_POLICY_SQL, "utf8");
    for (const item of RLS_REQUIRED_SNIPPETS) {
      if (!item.re.test(rlsSql)) {
        fail(`RLS policies missing: ${item.name}`);
      }
    }
  }

  const tables = extractCreateTables(sql);
  for (const [name, body] of tables) {
    const hasTenant = hasTenantIdColumn(body);
    if (hasTenant && emptyStringTenantDefault(body)) {
      fail(`table ${name}: empty-string tenant_id default/check is forbidden`);
    }
    if (!hasTenant && !GLOBAL_TABLE_ALLOWLIST.has(name)) {
      fail(
        `table ${name} has no tenant_id and is not on GLOBAL_TABLE_ALLOWLIST`,
      );
    }
  }

  for (const [name, body] of tables) {
    if (
      /^\s*tenant_product_id\s+text\b/im.test(body) &&
      !HOST_PRODUCT_COLUMN_ALLOWLIST.has(name)
    ) {
      fail(`host baseline table ${name}: unexpected tenant_product_id column`);
    }
  }

  // TenantProduct business tables: every product-owned table must carry an
  // explicit tenant_product_id (fail-closed GUC default, NOT NULL) and index.
  for (const spec of PRODUCT_BASELINES) {
    const file = join(ROOT, spec.path);
    if (!existsSync(file)) {
      fail(`missing product baseline: ${spec.path}`);
      continue;
    }
    const moduleSql = readFileSync(file, "utf8");
    const moduleTables = extractCreateTables(moduleSql);
    for (const [name, body] of moduleTables) {
      if (!spec.all && !spec.tables.includes(name)) continue;
      if (!/^\s*tenant_product_id\s+text\b/im.test(body)) {
        fail(`${spec.path}::${name}: product table must declare tenant_product_id`);
        continue;
      }
      if (!/^\s*tenant_id\s+text\b/im.test(body)) {
        fail(`${spec.path}::${name}: product table must declare tenant_id`);
      }
      if (!/tenant_product_id\s+text[^\n]*NOT NULL/i.test(body)) {
        fail(`${spec.path}::${name}: tenant_product_id must be NOT NULL`);
      }
      if (!/current_setting\(\s*'app\.tenant_product_id'/i.test(body)) {
        fail(`${spec.path}::${name}: tenant_product_id must default from app.tenant_product_id (fail closed)`);
      }
      if (!moduleSql.includes(`${name}_tenant_product_idx`)) {
        fail(`${spec.path}::${name}: missing tenant_product_id index`);
      }
    }
  }

  // Any data_scope table that carries tenant_product_id must allow the
  // tenant_product scope in its CHECK constraint.
  for (const spec of PRODUCT_BASELINES.map((s) => s.path)) {
    const file = join(ROOT, spec);
    if (!existsSync(file)) continue;
    const moduleSql = readFileSync(file, "utf8");
    for (const [name, body] of extractCreateTables(moduleSql)) {
      if (/^\s*data_scope\s+text/im.test(body) && /^\s*tenant_product_id\s+text/im.test(body)) {
        if (!body.includes("'tenant_product'")) {
          fail(`${spec}::${name}: data_scope CHECK must include tenant_product`);
        }
      }
    }
  }

  // Every module table carrying tenant_product_id must be either a checked
  // product business table or a three-scope config table (never a tenant asset
  // with an accidental product column).
  const productPaths = new Set(PRODUCT_BASELINES.map((s) => s.path));
  const configPaths = new Set(CONFIG_SCOPE_BASELINES);
  const moduleBaselines = [
    ...productPaths,
    ...configPaths,
  ];
  for (const rel of moduleBaselines) {
    const file = join(ROOT, rel);
    if (!existsSync(file)) continue;
    const moduleSql = readFileSync(file, "utf8");
    for (const [name, body] of extractCreateTables(moduleSql)) {
      if (!/^\s*tenant_product_id\s+text\b/im.test(body)) continue;
      const spec = PRODUCT_BASELINES.find((s) => s.path === rel);
      const isProduct = spec && (spec.all || spec.tables.includes(name));
      if (isProduct) {
        continue;
      }
      if (!configPaths.has(rel)) {
        fail(`${rel}::${name}: tenant_product_id present but table is not classified as product data`);
        continue;
      }
      const hasScopeCol = /^\s*(data_scope|scope)\s+text\b/im.test(body);
      if (!hasScopeCol) {
        fail(`${rel}::${name}: config table with tenant_product_id must declare data_scope/scope`);
      }
      if (!body.includes("'tenant_product'")) {
        fail(`${rel}::${name}: config scope CHECK must include tenant_product`);
      }
    }
  }

  // Membership is one table for two identity domains: a tenant row keeps a real
  // tenant id, a deployment row is tenant-less. The scope/tenant CHECK is the
  // single source of that rule (no sentinel tenant).
  const membership = tables.get("forge_user_tenants");
  if (membership) {
    if (/tenant_nonempty/.test(membership) || /tenant_id text NOT NULL/.test(membership)) {
      fail("forge_user_tenants must carry nullable tenant_id guarded by the domain CHECK");
    }
  }

  report();
}

function report() {
  if (violations.length) {
    console.error("TENANT SCHEMA violations:");
    for (const v of violations) console.error(`  ${v}`);
    process.exit(1);
  }
  console.log("TENANT SCHEMA OK.");
}

main();
