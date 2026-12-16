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
    name: "forge_user_tenants PK (user_id, tenant_id)",
    re: /forge_user_tenants_pkey PRIMARY KEY \(user_id, tenant_id\)/i,
  },
  {
    name: "forge_user_tenants tenant index",
    re: /CREATE INDEX forge_user_tenants_tenant_idx/i,
  },
  {
    name: "forge_user_tenants nonempty tenant",
    re: /forge_user_tenants_tenant_nonempty CHECK \(\(tenant_id <> ''/i,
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
    name: "forge_users is_platform_admin",
    re: /CREATE TABLE public\.forge_users[\s\S]*?is_platform_admin boolean DEFAULT false NOT NULL/i,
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
 * The frozen baseline still declares `is_platform_admin`; the terminal name
 * `is_super_admin` is reached only through the registered host migration
 * 0002. Assert both halves so a deleted or unregistered 0002 fails closed.
 */
function checkTerminalColumnName() {
  if (!existsSync(HOST_RENAME_MIGRATION)) {
    fail(
      `missing host rename migration (terminal column name): ${HOST_RENAME_MIGRATION}`,
    );
    return;
  }
  const renameSql = readFileSync(HOST_RENAME_MIGRATION, "utf8");
  if (!/RENAME COLUMN is_platform_admin TO is_super_admin/i.test(renameSql)) {
    fail(
      "0002_user_super_admin.sql missing: `RENAME COLUMN is_platform_admin TO is_super_admin`",
    );
  }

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
  const end = plan.indexOf("\n}", start);
  const body = end === -1 ? plan.slice(start) : plan.slice(start, end);
  if (!/user-super-admin/.test(body)) {
    fail(
      "host_migrations() does not register the user-super-admin migration",
    );
  }
  if (!/migrations\/0002_user_super_admin\.sql/.test(body)) {
    fail(
      "host_migrations() does not include migrations/0002_user_super_admin.sql",
    );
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

  // Membership is tenant-owned: tenant_id must be NOT NULL (no empty sentinel).
  const membership = tables.get("forge_user_tenants");
  if (membership) {
    if (!/tenant_id text NOT NULL/i.test(membership)) {
      fail("forge_user_tenants.tenant_id must be NOT NULL");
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
