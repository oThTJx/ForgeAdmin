/** component_key values this shell can render (must match pages/registry). */
export const KNOWN_KEYS = new Set<string>([
  "dashboard",
  "system.users",
  "system.roles",
  "system.menus",
  "system.depts",
  "system.dicts",
  "system.params",
  "monitor.sessions",
  "monitor.login_logs",
  "monitor.audit",
  "monitor.server",
  "ops.jobs",
  "ops.files",
  "biz.orders",
  "biz.crm.customers",
  "biz.crm.contacts",
  "biz.crm.opportunities",
  "biz.crm.activities",
  "biz.crm.products",
  "profile",
]);

export const isKnownKey = (key: string) => KNOWN_KEYS.has(key);
