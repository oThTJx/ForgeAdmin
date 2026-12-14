/**
 * Per-resource escape hatches on top of schema derivation.
 * Labels prefer existing i18n keys via titleKey / field.labelKey overrides.
 */

import type { ResourceOverrides } from "@/core/resources/derive";

const asArray = (value: unknown): unknown[] => (Array.isArray(value) ? value : []);
const orNull = (value: unknown): unknown =>
  value === undefined || value === "" ? null : value;
const orUndefined = (value: unknown): unknown =>
  value === undefined || value === "" ? undefined : value;

export type ResourceBehavior = {
  initialValues?: Record<string, unknown>;
  prepareInitial?: (row: Record<string, unknown>) => Record<string, unknown>;
  toBody?: (
    values: Record<string, unknown>,
    ctx: { mode: "create" | "edit"; row?: Record<string, unknown> },
  ) => Record<string, unknown>;
  resetPasswordPath?: (id: string) => string;
  pageSize?: number;
  softDelete?: boolean;
  excel?: boolean;
  batchDelete?: boolean;
  versionField?: string;
};

/**
 * Schema resource id → i18n dictionary namespace when they differ
 * (e.g. `system.users` → `users`, `customers` → `crm`).
 */
export const I18N_NAMESPACE_ALIAS: Record<string, string> = {
  "system.tenants": "tenants",
  "system.users": "users",
  "system.roles": "roles",
  "system.menus": "menus",
  "system.depts": "depts",
  "system.dict_types": "dicts",
  "system.dict_items": "dicts",
  "system.params": "params",
  "system.sessions": "sessions",
  "system.login_logs": "loginLogs",
  "system.audit": "audit",
  "system.monitor": "server",
  "messaging.inbox": "messaging",
  "messaging.campaigns": "messaging",
  "messaging.deliveries": "messaging",
  "messaging.templates": "messaging",
  "storage.files": "files",
  "task.jobs": "jobs",
  "task.schedules": "jobs",
  customers: "crm",
  contacts: "crm",
  opportunities: "crm",
  activities: "crm",
  products: "crm",
};

/** Schema resource id → product menu / registry component key when they differ. */
export const SCHEMA_TO_MENU_KEY: Record<string, string> = {
  orders: "biz.orders",
  customers: "biz.crm.customers",
  contacts: "biz.crm.contacts",
  opportunities: "biz.crm.opportunities",
  activities: "biz.crm.activities",
  products: "biz.crm.products",
  "system.dict_types": "system.dicts",
  "system.sessions": "monitor.sessions",
  "system.login_logs": "monitor.login_logs",
  "system.audit": "monitor.audit",
  "system.monitor": "monitor.server",
  "task.jobs": "ops.jobs",
  "task.schedules": "ops.jobs",
  "storage.files": "ops.files",
  "messaging.templates": "ops.messaging.templates",
};

const TECH_FIELDS = ["id", "version", "deleted", "owner_id", "dept_id", "attrs", "perm_version"];

export const RESOURCE_OVERRIDES: ResourceOverrides = {
  "system.tenants": {
    titleKey: "tenants.title",
    untranslated: TECH_FIELDS,
    fields: {},
  },
  "system.users": {
    titleKey: "users.title",
    untranslated: [...TECH_FIELDS, "permissions", "locale", "password_hash"],
    fields: {
      id: { hideInForm: true },
      username: { labelKey: "users.username" },
      tenant: { labelKey: "users.tenant", filterable: false },
      status: {
        labelKey: "users.status",
        editor: {
          type: "select",
          options: [
            { labelKey: "users.active", value: "active" },
            { labelKey: "users.disabled", value: "disabled" },
          ],
        },
        format: "status",
      },
      dept_id: {
        labelKey: "users.dept",
        editor: {
          type: "asyncSelect",
          endpoint: "/admin/depts",
          labelField: "name",
          valueField: "id",
        },
      },
      role_ids: {
        labelKey: "users.roles",
        format: "tags",
        editor: {
          type: "asyncSelect",
          endpoint: "/admin/roles",
          labelField: "name",
          valueField: "id",
          multiple: true,
        },
      },
      permissions: {
        labelKey: "users.permissions",
        hideInTable: true,
        hideInForm: true,
        filterable: false,
      },
      allowed_entries: {
        labelKey: "users.entries",
        hideInTable: true,
        format: "tags",
        editor: { type: "tags", options: [{ label: "admin", value: "admin" }] },
      },
    },
    extraColumns: [
      {
        key: "password",
        labelKey: "users.password",
        format: "password",
        hideInTable: true,
        onlyCreate: true,
        editor: { type: "password" },
      },
    ],
  },
  "system.roles": {
    titleKey: "roles.title",
    untranslated: TECH_FIELDS,
    fields: {
      id: { hideInForm: true },
      name: { labelKey: "roles.name" },
      remark: { labelKey: "roles.remark" },
      status: {
        labelKey: "roles.status",
        format: "status",
        editor: {
          type: "select",
          options: [
            { labelKey: "roles.statusActive", value: "active" },
            { labelKey: "roles.statusDisabled", value: "disabled" },
          ],
        },
      },
      sort: { labelKey: "roles.sort", editor: { type: "number", min: 0 } },
      data_scope: { labelKey: "roles.dataScope", editor: { type: "dataScope" } },
      // Only meaningful for `custom`; kept as its own registered field so the
      // value survives `validateFields()` and reaches `toBody`.
      dept_ids: { labelKey: "roles.scopeDepts", hideInTable: true, editor: { type: "deptTree" } },
      menu_ids: {
        labelKey: "roles.grants",
        format: "number",
        display: (row) => `${asArray(row.menu_ids).length}`,
        editor: { type: "permissionTree" },
      },
      builtin: { labelKey: "roles.builtin", hideInForm: true, format: "boolean" },
    },
  },
  // Dedicated MenusPage owns the editor; keep schema resource for authz only.
  "system.menus": {
    titleKey: "menus.title",
    untranslated: [
      ...TECH_FIELDS,
      "title",
      "title_i18n",
      "owner_id",
      "parent_id",
      "menu_type",
      "path",
      "component_key",
      "permission",
      "icon",
      "redirect",
      "active_path",
      "link_url",
      "iframe",
      "enabled",
      "visible",
      "keep_alive",
      "fixed_tab",
      "hide_tab",
      "always_show",
      "badge_dot",
      "badge_text",
      "query_params",
      "description",
      "sort",
    ],
    fields: {
      id: { hideInForm: true, hideInTable: true },
      title: { hideInForm: true, hideInTable: true, labelKey: "menus.titleLabel" },
      title_i18n: { hideInForm: true, hideInTable: true, labelKey: "menus.englishTitle" },
      parent_id: { hideInForm: true, hideInTable: true, labelKey: "menus.parent" },
      menu_type: { hideInForm: true, hideInTable: true, labelKey: "menus.type" },
      path: { hideInForm: true, hideInTable: true, labelKey: "menus.path" },
      component_key: { hideInForm: true, hideInTable: true, labelKey: "menus.componentKey" },
      permission: { hideInForm: true, hideInTable: true, labelKey: "menus.permission" },
      icon: { hideInForm: true, hideInTable: true, labelKey: "menus.icon" },
      redirect: { hideInForm: true, hideInTable: true },
      active_path: { hideInForm: true, hideInTable: true },
      link_url: { hideInForm: true, hideInTable: true },
      iframe: { hideInForm: true, hideInTable: true },
      enabled: { hideInForm: true, hideInTable: true, labelKey: "menus.enabled" },
      visible: { hideInForm: true, hideInTable: true, labelKey: "menus.visible" },
      keep_alive: { hideInForm: true, hideInTable: true },
      fixed_tab: { hideInForm: true, hideInTable: true },
      hide_tab: { hideInForm: true, hideInTable: true },
      always_show: { hideInForm: true, hideInTable: true },
      badge_dot: { hideInForm: true, hideInTable: true },
      badge_text: { hideInForm: true, hideInTable: true },
      query_params: { hideInForm: true, hideInTable: true },
      description: { hideInForm: true, hideInTable: true },
      sort: { hideInForm: true, hideInTable: true, labelKey: "menus.sort" },
      owner_id: { hideInForm: true, hideInTable: true, labelKey: "menus.owner_id" },
    },
  },
  "system.depts": {
    titleKey: "depts.title",
    untranslated: TECH_FIELDS,
    fields: {
      id: { hideInForm: true },
      name: { labelKey: "depts.name" },
      tenant_id: { labelKey: "depts.tenant", filterable: false },
      sort: { labelKey: "depts.sort" },
      status: { labelKey: "depts.status" },
      parent_id: {
        labelKey: "depts.parent",
        editor: {
          type: "asyncSelect",
          endpoint: "/admin/depts",
          labelField: "name",
          valueField: "id",
        },
      },
    },
  },
  "system.dict_types": {
    titleKey: "dicts.types",
    untranslated: TECH_FIELDS,
    fields: {
      id: { hideInForm: true },
      name: { labelKey: "dicts.name", required: true },
      code: { labelKey: "dicts.code", required: true },
      type_code: { labelKey: "dicts.typeCode" },
    },
  },
  "system.dict_items": {
    titleKey: "dicts.items",
    untranslated: TECH_FIELDS,
    fields: {
      id: { hideInForm: true },
      type_code: { labelKey: "dicts.typeCode", required: true },
      label: { labelKey: "dicts.label", required: true },
      label_i18n: { labelKey: "dicts.labelEn" },
      value: { labelKey: "dicts.value", required: true },
      sort: { labelKey: "dicts.sort" },
    },
  },
  "system.params": {
    titleKey: "params.title",
    untranslated: TECH_FIELDS,
    fields: {
      id: { hideInForm: true },
      key: { labelKey: "params.key", required: true },
      value: { labelKey: "params.value" },
      remark: { labelKey: "params.remark" },
    },
  },
  "system.sessions": {
    titleKey: "sessions.title",
    untranslated: [
      ...TECH_FIELDS,
      "created_at_unix",
      "entry_id",
      "expires_at_unix",
      "user_id",
      "session_id",
    ],
  },
  "system.login_logs": {
    titleKey: "loginLogs.title",
    untranslated: [...TECH_FIELDS, "at_unix", "user_id"],
    fields: {
      message: { labelKey: "loginLogs.message" },
    },
  },
  "system.audit": {
    titleKey: "audit.title",
    untranslated: [
      ...TECH_FIELDS,
      "actor_user_id",
      "after",
      "at_unix",
      "before",
      "record_id",
      "resource_id",
    ],
  },
  "messaging.inbox": {
    titleKey: "messaging.inboxTitle",
    untranslated: [
      ...TECH_FIELDS,
      "body",
      "category",
      "campaign_id",
      "source_module",
      "user_id",
      "created_at_unix",
      "level",
      "link",
      "read_at_unix",
      "title",
    ],
  },
  "messaging.campaigns": {
    titleKey: "messaging.campaignsTitle",
    untranslated: [...TECH_FIELDS, "audience", "channels", "status", "title", "body"],
  },
  "messaging.deliveries": {
    titleKey: "messaging.deliveriesTitle",
    untranslated: [...TECH_FIELDS, "channel", "status"],
    fields: {
      campaign_id: { labelKey: "messaging.campaign_id" },
      user_id: { labelKey: "messaging.user_id" },
      address: { labelKey: "messaging.address" },
      error: { labelKey: "messaging.error" },
      attempts: { labelKey: "messaging.attempts" },
    },
  },
  "messaging.templates": {
    titleKey: "messaging.templatesTitle",
    untranslated: [...TECH_FIELDS, "sms_mapping", "variables", "html_body"],
    fields: {
      template_key: { labelKey: "messaging.templateKey" },
      channel: { labelKey: "messaging.channel" },
      locale: { labelKey: "messaging.locale" },
      category: { labelKey: "messaging.category" },
      intent: { labelKey: "messaging.intent" },
      subject: { labelKey: "messaging.subject" },
      text_body: { labelKey: "messaging.textBody" },
      html_body: { labelKey: "messaging.htmlBody" },
      enabled: { labelKey: "messaging.enabled" },
    },
  },
  "system.monitor": {
    titleKey: "server.title",
    untranslated: [...TECH_FIELDS, "collected_at_unix", "metrics", "title"],
  },
  "storage.files": {
    titleKey: "files.title",
    untranslated: [
      ...TECH_FIELDS,
      "content_type",
      "created_at_unix",
      "sha256",
      "stored_name",
      "uploaded_by",
      "size_bytes",
    ],
    fields: {
      name: { labelKey: "files.fileName" },
    },
  },
  "task.jobs": {
    titleKey: "jobs.title",
    untranslated: [...TECH_FIELDS, "enqueued_by"],
    fields: {
      name: { labelKey: "jobs.job" },
    },
  },
  "task.schedules": {
    titleKey: "jobs.schedules",
    untranslated: [...TECH_FIELDS, "enqueued_by"],
    fields: {
      name: { labelKey: "jobs.job" },
    },
  },
  orders: {
    titleKey: "orders.title",
    untranslated: TECH_FIELDS,
    fields: {
      id: { hideInForm: true },
      title: { labelKey: "orders.fieldTitle" },
      qty: { labelKey: "orders.qty", format: "number" },
      owner_id: { labelKey: "orders.owner" },
      site: { labelKey: "orders.site" },
      dept_id: { labelKey: "orders.dept" },
      status: {
        labelKey: "common.status",
        format: "status",
        editor: {
          type: "select",
          options: [
            { labelKey: "orders.statusDraft", value: "draft" },
            { labelKey: "orders.statusPaid", value: "paid" },
            { labelKey: "orders.statusCancelled", value: "cancelled" },
          ],
        },
      },
    },
  },
  customers: {
    titleKey: "crm.customers",
    untranslated: TECH_FIELDS.filter((f) => f !== "owner_id"),
    fields: {
      id: { hideInForm: true },
      name: { labelKey: "crm.name" },
      industry: { labelKey: "crm.industry" },
      owner_id: {
        labelKey: "crm.owner",
        editor: {
          type: "asyncSelect",
          endpoint: "/admin/users",
          labelField: "username",
          valueField: "id",
        },
      },
      dept_id: { labelKey: "crm.dept" },
      status: {
        labelKey: "common.status",
        format: "status",
        editor: {
          type: "select",
          options: [
            { labelKey: "common.enabled", value: "active" },
            { labelKey: "common.disabled", value: "inactive" },
          ],
        },
      },
    },
  },
  contacts: {
    titleKey: "crm.contacts",
    untranslated: TECH_FIELDS.filter((f) => f !== "owner_id"),
    fields: {
      id: { hideInForm: true },
      name: { labelKey: "crm.name" },
      customer_id: {
        labelKey: "crm.customerId",
        editor: {
          type: "asyncSelect",
          endpoint: "/admin/customers",
          labelField: "name",
          valueField: "id",
        },
      },
      phone: { labelKey: "crm.phone" },
      email: { labelKey: "crm.email" },
      owner_id: {
        labelKey: "crm.owner",
        editor: {
          type: "asyncSelect",
          endpoint: "/admin/users",
          labelField: "username",
          valueField: "id",
        },
      },
    },
  },
  opportunities: {
    titleKey: "crm.opportunities",
    untranslated: TECH_FIELDS.filter((f) => f !== "owner_id"),
    fields: {
      id: { hideInForm: true },
      title: { labelKey: "crm.title" },
      customer_id: {
        labelKey: "crm.customerId",
        editor: {
          type: "asyncSelect",
          endpoint: "/admin/customers",
          labelField: "name",
          valueField: "id",
        },
      },
      stage: {
        labelKey: "crm.stage",
        format: "status",
        editor: {
          type: "select",
          options: [
            { labelKey: "crm.stageValues.qualify", value: "qualify" },
            { labelKey: "crm.stageValues.propose", value: "propose" },
            { labelKey: "crm.stageValues.negotiate", value: "negotiate" },
            { labelKey: "crm.stageValues.won", value: "won" },
            { labelKey: "crm.stageValues.lost", value: "lost" },
          ],
        },
      },
      amount: { labelKey: "crm.amount", format: "number" },
      owner_id: {
        labelKey: "crm.owner",
        editor: {
          type: "asyncSelect",
          endpoint: "/admin/users",
          labelField: "username",
          valueField: "id",
        },
      },
    },
  },
  activities: {
    titleKey: "crm.activities",
    untranslated: TECH_FIELDS.filter((f) => f !== "owner_id"),
    fields: {
      id: { hideInForm: true },
      subject: { labelKey: "crm.subject" },
      kind: {
        labelKey: "crm.kind",
        format: "status",
        editor: {
          type: "select",
          options: [
            { labelKey: "crm.kindValues.meeting", value: "meeting" },
            { labelKey: "crm.kindValues.call", value: "call" },
            { labelKey: "crm.kindValues.email", value: "email" },
            { labelKey: "crm.kindValues.task", value: "task" },
          ],
        },
      },
      customer_id: {
        labelKey: "crm.customerId",
        editor: {
          type: "asyncSelect",
          endpoint: "/admin/customers",
          labelField: "name",
          valueField: "id",
        },
      },
      opportunity_id: {
        labelKey: "crm.opportunityId",
        editor: {
          type: "asyncSelect",
          endpoint: "/admin/opportunities",
          labelField: "title",
          valueField: "id",
        },
      },
      due_at: { labelKey: "crm.dueAt" },
      owner_id: {
        labelKey: "crm.owner",
        editor: {
          type: "asyncSelect",
          endpoint: "/admin/users",
          labelField: "username",
          valueField: "id",
        },
      },
    },
  },
  products: {
    titleKey: "crm.products",
    untranslated: TECH_FIELDS,
    fields: {
      id: { hideInForm: true },
      name: { labelKey: "crm.name" },
      sku: { labelKey: "crm.sku" },
      price: { labelKey: "crm.price", format: "number" },
      unit: { labelKey: "crm.unit" },
    },
  },
};

export const RESOURCE_BEHAVIORS: Record<string, ResourceBehavior> = {
  "system.users": {
    initialValues: { status: "active", role_ids: [], allowed_entries: ["admin"] },
    resetPasswordPath: (id) =>
      `/admin/users/${encodeURIComponent(id)}/reset-password`,
    toBody: (values, { mode }) => ({
      username: values.username,
      ...(mode === "create" && values.password ? { password: values.password } : {}),
      status: values.status || "active",
      dept_id: orUndefined(values.dept_id),
      role_ids: asArray(values.role_ids),
      allowed_entries: asArray(values.allowed_entries).length
        ? asArray(values.allowed_entries)
        : ["admin"],
      locale: orUndefined(values.locale),
    }),
  },
  "system.roles": {
    initialValues: {
      menu_ids: [],
      dept_ids: [],
      data_scope: "self",
      status: "active",
      sort: 0,
    },
    // Role v2 payload: authorization is `menu_ids`; `permissions` is gone and
    // `id` is server-owned (`POST` rejects a client id with `client_id_forbidden`,
    // `PUT` takes it from the path).
    toBody: (values) => ({
      name: values.name,
      remark: orNull(values.remark),
      status: values.status || "active",
      sort: Number(values.sort ?? 0),
      data_scope: values.data_scope || "self",
      menu_ids: asArray(values.menu_ids),
      ...(values.data_scope === "custom" ? { dept_ids: asArray(values.dept_ids) } : {}),
    }),
  },
  "system.depts": {
    initialValues: { status: "active", sort: 0 },
    toBody: (values) => ({
      id: values.id || undefined,
      parent_id: orNull(values.parent_id),
      name: values.name,
      sort: Number(values.sort ?? 0),
      status: values.status || "active",
    }),
  },
  "system.dict_types": {
    toBody: (values) => ({
      id: values.id || undefined,
      name: values.name,
      code: values.code,
      remark: orNull(values.remark),
    }),
  },
  "system.dict_items": {
    toBody: (values) => ({
      id: values.id || undefined,
      type_code: values.type_code ?? values.dict_type,
      label: values.label,
      label_i18n: orNull(values.label_i18n),
      value: values.value,
      sort: Number(values.sort ?? 0),
    }),
  },
  "system.params": {
    toBody: (values) => ({
      id: values.id || undefined,
      key: values.key,
      value: values.value,
      remark: orNull(values.remark),
    }),
  },
  orders: {
    softDelete: true,
    excel: true,
    batchDelete: true,
    versionField: "version",
    toBody: (values) => ({
      id: values.id || undefined,
      title: values.title,
      qty: Number(values.qty ?? 0),
      amount_minor: Number(values.amount_minor ?? 0),
      currency: values.currency,
      owner_id: orNull(values.owner_id),
      site: orNull(values.site),
      dept_id: orNull(values.dept_id),
      version: values.version,
    }),
  },
  customers: {
    softDelete: true,
    excel: true,
    batchDelete: true,
    versionField: "version",
    toBody: (values) => ({
      id: values.id || undefined,
      name: values.name,
      status: values.status,
      industry: orNull(values.industry),
      owner_id: orNull(values.owner_id),
      dept_id: orNull(values.dept_id),
      version: values.version,
    }),
  },
  contacts: {
    softDelete: true,
    versionField: "version",
    toBody: (values) => ({
      id: values.id || undefined,
      customer_id: values.customer_id,
      name: values.name,
      email: orNull(values.email),
      phone: orNull(values.phone),
      owner_id: orNull(values.owner_id),
      dept_id: orNull(values.dept_id),
      version: values.version,
    }),
  },
  opportunities: {
    softDelete: true,
    versionField: "version",
    initialValues: { stage: "qualify", amount: 0 },
    toBody: (values) => ({
      id: values.id || undefined,
      customer_id: values.customer_id,
      title: values.title,
      stage: values.stage || "qualify",
      amount: Number(values.amount ?? 0),
      owner_id: orNull(values.owner_id),
      dept_id: orNull(values.dept_id),
      version: values.version,
    }),
  },
  activities: {
    softDelete: true,
    versionField: "version",
    toBody: (values) => ({
      id: values.id || undefined,
      subject: values.subject,
      kind: orNull(values.kind),
      customer_id: orNull(values.customer_id),
      opportunity_id: orNull(values.opportunity_id),
      due_at: orNull(values.due_at),
      owner_id: orNull(values.owner_id),
      version: values.version,
    }),
  },
  products: {
    softDelete: true,
    versionField: "version",
    initialValues: { price: 0, unit: "ea" },
    toBody: (values) => ({
      id: values.id || undefined,
      sku: values.sku,
      name: values.name,
      price: Number(values.price ?? 0),
      unit: values.unit || "ea",
      version: values.version,
    }),
  },
};
