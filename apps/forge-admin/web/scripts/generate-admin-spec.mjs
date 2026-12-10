#!/usr/bin/env node
/**
 * Emit src/spec/generated.ts from the committed Admin Stable v1 schema artifact.
 */
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { normalizeArtifactBytes } from "./artifact-bytes.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const schemaPath = join(root, "src", "spec", "admin-schema.json");
const outPath = join(root, "src", "spec", "generated.ts");

const raw = readFileSync(schemaPath);
const sha256 = createHash("sha256")
  .update(normalizeArtifactBytes(raw))
  .digest("hex");
const doc = JSON.parse(raw.toString("utf8"));

if (typeof doc.schema_version !== "number") {
  throw new Error("admin-schema.json missing schema_version");
}
if (!Array.isArray(doc.resources)) {
  throw new Error("admin-schema.json missing resources[]");
}

const ids = doc.resources.map((r) => r.id);
const dup = ids.find((id, i) => ids.indexOf(id) !== i);
if (dup) {
  throw new Error(`duplicate resource id: ${dup}`);
}

const fieldKindToTs = {
  text: "string",
  int: "number",
  float: "number",
  bool: "boolean",
  timestamp: "string",
  date: "string",
  json: "unknown",
  uuid: "string",
  decimal: "string",
  enum: "string",
};

function lit(value) {
  return JSON.stringify(value);
}

function ident(key) {
  return /^[A-Za-z_][A-Za-z0-9_]*$/.test(key) ? key : lit(key);
}

function collectComponentKeys(resource) {
  const views = resource.views ?? {};
  const keys = [];
  for (const view of Object.values(views)) {
    if (view && typeof view.component_key === "string" && view.component_key) {
      keys.push(view.component_key);
    }
  }
  return [...new Set(keys)].sort();
}

const resourceBlocks = [];
const typeMapEntries = [];
const resourcesObjectEntries = [];

for (const resource of doc.resources) {
  const id = resource.id;
  const fields = resource.fields ?? [];
  const actions = (resource.actions ?? []).map((a) => a.name).sort();
  const fieldKeys = fields.map((f) => f.key).sort();
  const componentKeys = collectComponentKeys(resource);

  const fieldTypeLines = fields
    .map((f) => {
      const ts = fieldKindToTs[f.kind] ?? "unknown";
      const optional = f.nullable ? "?" : "";
      return `    ${ident(f.key)}${optional}: ${ts};`;
    })
    .join("\n");

  const inputLines = fields
    .filter((f) => f.form === "read_write")
    .map((f) => {
      const ts = fieldKindToTs[f.kind] ?? "unknown";
      const optional = f.nullable ? "?" : "";
      return `    ${ident(f.key)}${optional}: ${ts};`;
    })
    .join("\n");

  const idTypeName = id
    .split(/[^A-Za-z0-9]+/)
    .filter(Boolean)
    .map((p) => p[0].toUpperCase() + p.slice(1))
    .join("");

  resourceBlocks.push(`export type ${idTypeName}Row = {
${fieldTypeLines || "    // no fields"}
};

export type ${idTypeName}Input = {
${inputLines || "    // no writable fields"}
};
`);

  const fieldKeyUnion =
    fieldKeys.length === 0 ? "never" : fieldKeys.map(lit).join(" | ");
  const actionUnion =
    actions.length === 0 ? "never" : actions.map(lit).join(" | ");
  const componentUnion =
    componentKeys.length === 0 ? "never" : componentKeys.map(lit).join(" | ");

  typeMapEntries.push(`  ${lit(id)}: {
    id: ${lit(id)};
    row: ${idTypeName}Row;
    input: ${idTypeName}Input;
    fields: ${fieldKeyUnion};
    actions: ${actionUnion};
    componentKeys: ${componentUnion};
  };`);

  resourcesObjectEntries.push(`  ${lit(id)}: ${lit({
    id,
    accessPermission: resource.permissions?.access ?? null,
    ownerId: resource.owner_id ?? "",
    fields: fieldKeys,
    actions,
    componentKeys,
  })} as const`);
}

const resourceIdUnion = ids.map(lit).join(" | ");

const header = `/* eslint-disable */
/**
 * GENERATED FILE — do not edit by hand.
 * Source: apps/forge-admin/web/src/spec/admin-schema.json
 * SHA-256: ${sha256}
 */
`;

const body = `${header}
export const ADMIN_SCHEMA_VERSION = ${lit(doc.schema_version)} as const;
export const ADMIN_SCHEMA_CHECKSUM = ${lit(doc.checksum)} as const;
export const ADMIN_SCHEMA_SHA256 = ${lit(sha256)} as const;

export const RESOURCE_IDS = [
${ids.map((id) => `  ${lit(id)},`).join("\n")}
] as const;

export type ResourceId = ${resourceIdUnion};

${resourceBlocks.join("\n")}
export type ResourceTypeMap = {
${typeMapEntries.join("\n")}
};

export const RESOURCES = {
${resourcesObjectEntries.join(",\n")}
} as const satisfies {
  [K in ResourceId]: {
    id: K;
    accessPermission: string | null;
    ownerId: string;
    fields: readonly string[];
    actions: readonly string[];
    componentKeys: readonly string[];
  };
};
`;

writeFileSync(outPath, body);
console.log(
  `generated ${outPath} (${ids.length} resources, sha256=${sha256.slice(0, 12)}…)`,
);

// --- registry.tsx from active schema (Task 9) ---
const registryPath = join(root, "src", "runtime", "registry.ts");

/** component_key → { importPath, exportName } */
const IMPORT_CATALOG = {
  dashboard: { importPath: "../pages/dashboard", exportName: "DashboardPage" },
  "system.users": { importPath: "../pages/users", exportName: "UsersPage" },
  "system.roles": { importPath: "../pages/roles", exportName: "RolesPage" },
  "system.menus": { importPath: "../pages/menus", exportName: "MenusPage" },
  "system.depts": { importPath: "../pages/depts", exportName: "DeptsPage" },
  "system.dicts": { importPath: "../pages/dicts", exportName: "DictsPage" },
  "system.params": { importPath: "../pages/params", exportName: "ParamsPage" },
  "monitor.sessions": {
    importPath: "../pages/sessions",
    exportName: "SessionsPage",
  },
  "monitor.login_logs": {
    importPath: "../pages/login-logs",
    exportName: "LoginLogsPage",
  },
  "monitor.audit": { importPath: "../pages/audit", exportName: "AuditPage" },
  "monitor.server": {
    importPath: "../pages/server-monitor",
    exportName: "ServerMonitorPage",
  },
  "ops.jobs": { importPath: "../pages/jobs", exportName: "JobsPage" },
  "ops.files": { importPath: "../pages/files", exportName: "FilesPage" },
  "ops.messaging.inbox": {
    importPath: "../pages/messaging",
    exportName: "MessagingInboxPage",
  },
  "ops.messaging.campaigns": {
    importPath: "../pages/messaging",
    exportName: "MessagingCampaignsPage",
  },
  "ops.messaging.deliveries": {
    importPath: "../pages/messaging",
    exportName: "MessagingDeliveriesPage",
  },
  "ops.assistant": {
    importPath: "../pages/assistant",
    exportName: "AssistantPage",
  },
  "ops.kb": {
    importPath: "../pages/kb",
    exportName: "KbPage",
  },
  "ops.runs": {
    importPath: "../pages/runs",
    exportName: "RunsPage",
  },
  "system.infra.mail": {
    importPath: "../pages/integrations",
    exportName: "MailConfigPage",
  },
  "system.infra.sms": {
    importPath: "../pages/integrations",
    exportName: "SmsConfigPage",
  },
  "system.infra.storage": {
    importPath: "../pages/integrations",
    exportName: "StorageConfigPage",
  },
  "system.infra.channels": {
    importPath: "../pages/integrations",
    exportName: "ChannelsConfigPage",
  },
  "system.infra.payment": {
    importPath: "../pages/payment",
    exportName: "PaymentConfigPage",
  },
  "system.infra.payment.operations": {
    importPath: "../pages/payment",
    exportName: "PaymentOperationsPage",
  },
  "system.infra.ai.overview": {
    importPath: "../pages/ai",
    exportName: "AiOverviewPage",
  },
  "system.infra.ai.connections": {
    importPath: "../pages/ai",
    exportName: "AiConnectionsPage",
  },
  "system.infra.ai.models": {
    importPath: "../pages/ai",
    exportName: "AiModelsPage",
  },
  "system.infra.ai.routes": {
    importPath: "../pages/ai",
    exportName: "AiRoutesPage",
  },
  "system.infra.ai.prompts": {
    importPath: "../pages/ai",
    exportName: "AiPromptsPage",
  },
  "system.infra.ai.invocations": {
    importPath: "../pages/ai",
    exportName: "AiInvocationsPage",
  },
  "system.infra.ai.usage": {
    importPath: "../pages/ai",
    exportName: "AiUsagePage",
  },

  "member.users": {
    importPath: "../pages/members",
    exportName: "MembersPage",
  },
  "biz.orders": { importPath: "../pages/orders", exportName: "OrderList" },
  "biz.crm.customers": {
    importPath: "../pages/crm",
    exportName: "CrmCustomersPage",
  },
  "biz.crm.contacts": {
    importPath: "../pages/crm",
    exportName: "CrmContactsPage",
  },
  "biz.crm.opportunities": {
    importPath: "../pages/crm",
    exportName: "CrmOpportunitiesPage",
  },
  "biz.crm.activities": {
    importPath: "../pages/crm",
    exportName: "CrmActivitiesPage",
  },
  "biz.crm.products": {
    importPath: "../pages/crm",
    exportName: "CrmProductsPage",
  },
  "biz.mall": {
    importPath: "../admin/modules/mall/OrderList",
    exportName: "MallOrderList",
  },
  "biz.distribution": {
    importPath: "../admin/modules/distribution/PlanList",
    exportName: "DistributionPlanList",
  },
  "biz.distribution.commission": {
    importPath: "../admin/modules/distribution/CommissionTab",
    exportName: "DistributionCommissionTab",
  },
  "biz.affiliate": {
    importPath: "../admin/modules/affiliate/SettlementList",
    exportName: "AffiliateSettlementList",
  },
  profile: { importPath: "../pages/profile", exportName: "ProfilePage" },
};

/** resource id → shell component key (null = no page). */
const RESOURCE_COMPONENT_MAP = {
  activities: "biz.crm.activities",
  contacts: "biz.crm.contacts",
  customers: "biz.crm.customers",
  opportunities: "biz.crm.opportunities",
  orders: "biz.orders",
  products: "biz.crm.products",
  "mall.order": "biz.mall",
  "distribution.plan": "biz.distribution",
  "affiliate.settlement": "biz.affiliate",
  "storage.files": "ops.files",
  "system.audit": "monitor.audit",
  "system.depts": "system.depts",
  "system.dict_items": "system.dicts",
  "system.dict_types": "system.dicts",
  "system.login_logs": "monitor.login_logs",
  "system.menus": "system.menus",
  "system.monitor": "monitor.server",
  "system.params": "system.params",
  "system.roles": "system.roles",
  "system.sessions": "monitor.sessions",
  "system.users": "system.users",
  "task.jobs": "ops.jobs",
  "task.schedules": "ops.jobs",
  "messaging.inbox": "ops.messaging.inbox",
  "messaging.campaigns": "ops.messaging.campaigns",
  "messaging.deliveries": "ops.messaging.deliveries",
};

const SHELL_KEYS = [
  "dashboard",
  "system.users",
  "system.roles",
  "system.menus",
  "system.depts",
  "system.dicts",
  "system.params",
  "system.infra.mail",
  "system.infra.sms",
  "system.infra.storage",
  "system.infra.channels",
  "system.infra.payment",
  "system.infra.payment.operations",
  "system.infra.ai.overview",
  "system.infra.ai.connections",
  "system.infra.ai.models",
  "system.infra.ai.routes",
  "system.infra.ai.prompts",
  "system.infra.ai.invocations",
  "system.infra.ai.usage",

  "member.users",
  "monitor.sessions",
  "monitor.login_logs",
  "monitor.audit",
  "monitor.server",
  "ops.jobs",
  "ops.files",
  "ops.messaging.inbox",
  "ops.messaging.campaigns",
  "ops.messaging.deliveries",
  "ops.assistant",
  "ops.kb",
  "ops.runs",
  "profile",
];

const activeKeys = new Set(SHELL_KEYS);
for (const resource of doc.resources) {
  for (const key of collectComponentKeys(resource)) {
    activeKeys.add(key);
  }
  const mapped = RESOURCE_COMPONENT_MAP[resource.id];
  if (typeof mapped === "string") {
    activeKeys.add(mapped);
  }
  for (const slot of resource.slots ?? []) {
    if (slot && typeof slot.component_key === "string" && slot.component_key) {
      activeKeys.add(slot.component_key);
    }
  }
}
// Top-level additive UI slots (UiSlotContribution projection).
for (const slot of doc.slots ?? []) {
  if (slot && typeof slot.component_key === "string" && slot.component_key) {
    activeKeys.add(slot.component_key);
  }
}

const registryKeys = [...activeKeys]
  .filter((k) => IMPORT_CATALOG[k])
  .sort((a, b) => a.localeCompare(b));

const keyLiteral = (key) =>
  /^[A-Za-z_][A-Za-z0-9_]*$/.test(key) ? key : JSON.stringify(key);

const pageVariable = (key) => `page_${key.replace(/[^A-Za-z0-9_]/g, "_")}`;

const pageDeclarations = registryKeys.map((key) => {
  const { importPath, exportName } = IMPORT_CATALOG[key];
  return `const ${pageVariable(key)} = createLazyPage(() =>
    import(${JSON.stringify(importPath)}).then((m) => m.${exportName}),
  );`;
});

const registryEntries = registryKeys.map((key) => {
  return `  ${keyLiteral(key)}: ${pageVariable(key)}.Component,`;
});

const preloadEntries = registryKeys.map((key) => {
  return `  ${keyLiteral(key)}: ${pageVariable(key)}.preload,`;
});

const registryBody = `import type { ComponentType } from "react";
import { createLazyPage } from "./lazy-page";
import { installRegistry } from "@/runtime/registry-handle";

/**
 * GENERATED FILE — do not edit by hand.
 * Source: apps/forge-admin/web/src/spec/admin-schema.json
 * SHA-256: ${sha256}
 *
 * componentKey → page. Module UI under src/admin/modules/<name> is imported only
 * when the active schema includes that module's resource/component_key.
 */
${pageDeclarations.join("\n")}

export const componentRegistry: Record<string, ComponentType> = {
${registryEntries.join("\n")}
};

/**
 * Same loader state as componentRegistry. Menu intent (hover / focus) preloads
 * through this map, so navigating after it resolves commits the page without a
 * Suspense fallback frame.
 */
export const componentPreloaders: Record<string, () => Promise<void>> = {
${preloadEntries.join("\n")}
};

// Hand the tables to the runtime so menu state, prefetch and the shell manifest
// can query them without importing this file (which imports every page).
installRegistry({ registry: componentRegistry, preloaders: componentPreloaders });
`;

writeFileSync(registryPath, registryBody);
console.log(
  `generated ${registryPath} (${registryEntries.length} keys; mall=${activeKeys.has("biz.mall")})`,
);
