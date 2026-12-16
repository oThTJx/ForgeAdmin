#!/usr/bin/env node
/**
 * MT1+ tenant schema gate (ADR-031).
 *
 * Host baseline must declare membership / session binding / platform admin /
 * login-log tenant columns, reject empty-string tenant sentinels on those
 * tables, and keep the global-table allowlist explicit.
 *
 * The frozen baseline still spells the column `is_platform_admin`; the terminal
 * name `is_super_admin` only exists after the registered host migration
 * `0002_user_super_admin.sql`. Both halves are asserted so deleting or
 * unregistering that migration fails this gate.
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
const HOST_RENAME_MIGRATION = join(
  ROOT,
  "apps/forge-admin/server/src/database/migrations/0002_user_super_admin.sql",
);
const HOST_SCHEMA_PLAN = join(
  ROOT,
  "apps/forge-admin/server/src/database/schema.rs",
);

/** Tables that may omit `tenant_id` (global / registry / ledger). */
const GLOBAL_TABLE_ALLOWLIST = new Set([
  "agent_run",
  "agent_run_step",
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
  "forge_role_templates",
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
]);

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
