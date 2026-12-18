import type { PageArchetype } from "@/core/page-meta";

/**
 * Explicit page shape per component key. The route-chunk skeleton uses this so
 * every page loads into its own geometry. New registry keys must be listed here
 * (tests/shell/page-archetypes.test.ts enforces coverage).
 */
export const PAGE_ARCHETYPES: Record<string, PageArchetype> = {
  dashboard: "dashboard",
  profile: "form",

  "member.users": "table",

  "system.tenants": "table",
  "system.apps": "settings",
  "system.users": "table",
  "system.roles": "table",
  "system.products": "table",
  "system.menus": "table",
  "system.depts": "table",
  "system.dicts": "table",
  "settings.general": "settings",
  "settings.deployment": "settings",

  "system.infra.mail": "settings",
  "system.infra.sms": "settings",
  "system.infra.storage": "settings",
  "system.infra.channels": "settings",
  "system.infra.payment": "settings",
  "system.infra.payment.operations": "settings",
  "system.infra.messaging_business": "settings",
  "ops.messaging.business": "settings",
  "system.infra.ai.overview": "dashboard",
  "system.infra.ai.connections": "settings",
  "system.infra.ai.models": "settings",
  "system.infra.ai.routes": "settings",
  "system.infra.ai.budgets": "settings",
  "system.infra.ai.prompts": "settings",
  "system.infra.ai.invocations": "table",
  "system.infra.ai.usage": "table",


  "monitor.sessions": "table",
  "monitor.login_logs": "table",
  "monitor.audit": "table",
  "monitor.server": "dashboard",

  "ops.jobs": "table",
  "ops.files": "table",
  "ops.runs": "table",
  "ops.assistant": "chat",
  "ops.kb": "table",
  "ops.mcp": "table",
  "ops.messaging.inbox": "table",
  "ops.messaging.campaigns": "table",
  "ops.messaging.deliveries": "table",
  "ops.messaging.suppressions": "table",
  "ops.messaging.templates": "table",

  "biz.distribution": "settings",
  "biz.mall": "settings",
  "content.cms": "settings",
  "biz.crm.workbench": "dashboard",
  "biz.crm.customers": "table",
  "biz.crm.contacts": "table",
  "biz.crm.opportunities": "table",
  "biz.crm.products": "table",
  "biz.crm.activities": "table",
};

export function pageArchetype(componentKey: string): PageArchetype {
  return PAGE_ARCHETYPES[componentKey] ?? "table";
}
