import type { Translator } from "./i18n";

export type PermissionKind = "action" | "scope" | "field" | "wildcard";

export type PermissionParts = {
  code: string;
  prefix: string;
  group: string;
  label: string;
  kind: PermissionKind;
};

const RESOURCE_LABEL_KEYS: Record<string, string> = {
  "system.user": "users.title",
  "system.role": "roles.title",
  "system.menu": "menus.title",
  "system.dept": "depts.title",
  "system.dict": "dicts.title",
  "system.param": "params.title",
  "system.session": "sessions.title",
  "system.login_log": "loginLogs.title",
  "system.monitor": "server.title",
  "system.apikey": "profile.apiKeys",
  audit: "audit.title",
  orders: "orders.title",
  customers: "crm.customers",
  contacts: "crm.contacts",
  opportunities: "crm.opportunities",
  activities: "crm.activities",
  products: "crm.products",
  member: "members.title",
  "messaging.inbox": "messaging.inboxTitle",
  "messaging.campaign": "messaging.campaignsTitle",
  "messaging.delivery": "messaging.campaignsTitle",
  storage: "files.title",
  task: "jobs.title",
  integrations: "integrations.title",
  "integrations.ai": "integrations.permissionGroups.ai",
  "integrations.mail": "integrations.permissionGroups.mail",
  "integrations.sms": "integrations.permissionGroups.sms",
  "integrations.storage": "integrations.permissionGroups.storage",
  "integrations.payment": "integrations.permissionGroups.payment",
  "integrations.channel": "integrations.permissionGroups.channel",
  assistant: "assistant.title",
  "admin.saved_views": "listViews.views",
};

const ACTION_LABEL_KEYS: Record<string, string> = {
  access: "permissions.actions.access",
  read: "permissions.actions.read",
  create: "permissions.actions.create",
  update: "permissions.actions.update",
  delete: "permissions.actions.delete",
  manage: "permissions.actions.manage",
  kick: "permissions.actions.kick",
  enqueue: "permissions.actions.enqueue",
  run: "permissions.actions.run",
  schedule: "permissions.actions.schedule",
  upload: "permissions.actions.upload",
  chat: "permissions.actions.chat",
  share: "permissions.actions.share",
};

const SCOPE_LABEL_KEYS: Record<string, string> = {
  "scope.all": "permissions.scope.all",
  "scope.dept": "permissions.scope.dept",
};

function humanize(value: string): string {
  return value
    .replaceAll("_", " ")
    .replaceAll(".", " ")
    .replace(/\b\w/g, (letter) => letter.toUpperCase());
}

function resourcePrefix(code: string): string {
  return Object.keys(RESOURCE_LABEL_KEYS)
    .filter((prefix) => code === prefix || code.startsWith(`${prefix}.`))
    .sort((left, right) => right.length - left.length)[0] ?? code;
}

export function permissionParts(code: string, t: Translator): PermissionParts {
  if (code === "*") {
    return {
      code,
      prefix: "*",
      group: t("permissions.title"),
      label: t("permissions.fullAccess"),
      kind: "wildcard",
    };
  }

  const prefix = resourcePrefix(code);
  const rest = code === prefix ? "" : code.slice(prefix.length + 1);
  const group = t(RESOURCE_LABEL_KEYS[prefix] ?? humanize(prefix));

  if (SCOPE_LABEL_KEYS[rest]) {
    return {
      code,
      prefix,
      group,
      label: t(SCOPE_LABEL_KEYS[rest]),
      kind: "scope",
    };
  }

  if (rest.startsWith("field.")) {
    return {
      code,
      prefix,
      group,
      label: t("permissions.field", { field: rest.slice("field.".length) }),
      kind: "field",
    };
  }

  return {
    code,
    prefix,
    group,
    label: ACTION_LABEL_KEYS[rest] ? t(ACTION_LABEL_KEYS[rest]) : humanize(rest || code),
    kind: "action",
  };
}
