/**
 * SKU-aware active component-key derivation (ADR-034).
 *
 * Single source: the admin-schema artifact exported by the SKU binary carries
 * the compiled signal (`compiled_modules` from the host module registry and
 * `compiled_features` from the host Cargo feature set). Build-time page
 * activation follows that binary:
 *   - schema-derived keys: resource views / RESOURCE_COMPONENT_MAP / slots;
 *   - shell keys backed by kernel/base modules: always present;
 *   - module/feature-gated shell keys (console, AI overview, CRM workbench,
 *     distribution, member, payment): present only when the SKU compiled the
 *     owning module/feature.
 * Shell-only pages with no compiled-module gate (dashboard, profile,
 * assistant/kb/mcp/runs — matching SHELL_ONLY_KEYS in check-admin-frontends)
 * stay unconditional.
 */

export const CONSOLE_KEYS = [
  "system.apps",
  "system.menus",
  "system.products",
  "system.tenants",
];

/** resource id → shell component key (null = no page). */
export const RESOURCE_COMPONENT_MAP = {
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
  "messaging.deliveries": "ops.messaging.deliveries",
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

/** Kernel / base-module shell pages present in every admin SKU. */
const SHELL_KEYS = [
  "dashboard",
  "system.users",
  "system.roles",
  "system.depts",
  "system.dicts",
  "settings.general",
  "system.infra.mail",
  "system.infra.sms",
  "system.infra.storage",
  "system.infra.channels",
  "monitor.sessions",
  "monitor.login_logs",
  "monitor.audit",
  "monitor.server",
  "ops.jobs",
  "ops.files",
  "ops.messaging.inbox",
  "ops.messaging.campaigns",
  "ops.messaging.deliveries",
  "ops.messaging.suppressions",
  "ops.messaging.templates",
  "ops.assistant",
  "ops.kb",
  "ops.mcp",
  "ops.runs",
  "profile",
];

/** Shell keys owned by an optional module or the platform console feature. */
const SKU_GATED_SHELL_KEYS = {
  "settings.deployment": { feature: "module-console" },
  "system.apps": { feature: "module-console" },
  "system.menus": { feature: "module-console" },
  "system.products": { feature: "module-console" },
  "system.tenants": { feature: "module-console" },
  "system.infra.payment": { module: "forge.module.payment" },
  "system.infra.payment.operations": { module: "forge.module.payment" },
  "system.infra.messaging_business": { module: "forge.module.messaging_business" },
  "ops.messaging.business": { module: "forge.module.messaging_business" },
  "system.infra.ai.overview": { module: "forge.module.ai" },
  "biz.crm.workbench": { module: "forge.module.crm" },
  "biz.distribution": { module: "forge.module.distribution" },
  "member.users": { module: "forge.module.member" },
};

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

/**
 * Derive the sorted active component keys for the SKU that exported `doc`.
 * Fails closed when the schema artifact lacks the compiled SKU signal.
 */
export function deriveActiveKeys(doc) {
  if (
    !Array.isArray(doc.compiled_modules) ||
    !Array.isArray(doc.compiled_features)
  ) {
    throw new Error(
      "admin-schema.json missing compiled_modules/compiled_features (SKU build metadata from export-admin-schema)",
    );
  }
  const compiledModules = new Set(doc.compiled_modules);
  const compiledFeatures = new Set(doc.compiled_features);

  const activeKeys = new Set(SHELL_KEYS);
  for (const [key, gate] of Object.entries(SKU_GATED_SHELL_KEYS)) {
    if (gate.feature && compiledFeatures.has(gate.feature)) {
      activeKeys.add(key);
    }
    if (gate.module && compiledModules.has(gate.module)) {
      activeKeys.add(key);
    }
  }

  for (const resource of doc.resources ?? []) {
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

  return [...activeKeys].sort((a, b) => a.localeCompare(b));
}
