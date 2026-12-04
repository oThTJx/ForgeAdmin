import type { Translator } from "./i18n";


export type EditorType =
  | "text"
  | "password"
  | "textarea"
  | "number"
  | "switch"
  | "select"
  | "asyncSelect"
  | "permissionCodes"
  | "menuTree"
  | "tags";

export type SelectOption = {
  value: string | number;
  label?: string;
  labelKey?: string;
};

export type FieldEditor = {
  type: EditorType;
  options?: SelectOption[];
  multiple?: boolean;
  allowClear?: boolean;
  /** asyncSelect */
  endpoint?: string;
  labelField?: string;
  valueField?: string;
  /** number */
  min?: number;
  precision?: number;
  /** textarea */
  rows?: number;
};

export type ColumnFormat =
  | "text"
  | "number"
  | "status"
  | "boolean"
  | "datetime"
  | "unix"
  | "array"
  | "tags"
  | "json"
  | "bytes"
  | "password";

export type ColumnDef = {
  key: string;
  label?: string;
  labelKey?: string;
  required?: boolean;
  /** false = readonly (id, computed columns). */
  editable?: boolean;
  /** Password-style: only shown when creating. */
  onlyCreate?: boolean;
  hideInTable?: boolean;
  hideInForm?: boolean;
  /** Explicit search-form opt-in/out; defaults from the field editor/format. */
  filterable?: boolean;
  editor?: FieldEditor;
  format?: ColumnFormat;
  width?: number;
  display?: (row: Record<string, unknown>) => unknown;
};

export type CrudCapabilities = {
  create: boolean;
  edit: boolean;
  delete: boolean;
  softDelete: boolean;
  excel: boolean;
  batchDelete: boolean;
  /** Server-enforced version column (optimistic lock). */
  versionField?: string;
};

export type CrudResource = {
  key: string;
  titleKey: string;
  listPath: string;
  writePath: string;
  idField: string;
  pageSize: number;
  searchable: boolean;
  capabilities: CrudCapabilities;
  columns: ColumnDef[];
  initialValues?: Record<string, unknown>;
  prepareInitial?: (row: Record<string, unknown>) => Record<string, unknown>;
  toBody?: (
    values: Record<string, unknown>,
    ctx: { mode: "create" | "edit"; row?: Record<string, unknown> },
  ) => Record<string, unknown>;
  /** Admin password reset endpoint (users only today). */
  resetPasswordPath?: (id: string) => string;
};

const BASE: CrudCapabilities = {
  create: true,
  edit: true,
  delete: true,
  softDelete: false,
  excel: false,
  batchDelete: false,
};

const SOFT_CAPABILITIES: CrudCapabilities = {
  ...BASE,
  softDelete: true,
  excel: true,
  batchDelete: true,
  versionField: "version",
};

const asArray = (value: unknown): unknown[] => (Array.isArray(value) ? value : []);
const text = (value: unknown): string => (value == null ? "" : String(value));
const orNull = (value: unknown): unknown => (value === undefined || value === "" ? null : value);
const orUndefined = (value: unknown): unknown => (value === undefined || value === "" ? undefined : value);

const STATUS_OPTIONS: SelectOption[] = [
  { labelKey: "users.active", value: "active" },
  { labelKey: "users.disabled", value: "disabled" },
];

export const usersResource: CrudResource = {
  key: "system.users",
  titleKey: "users.title",
  listPath: "/admin/users",
  writePath: "/admin/users",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: { ...BASE },
  resetPasswordPath: (id) => `/admin/users/${encodeURIComponent(id)}/reset-password`,
  columns: [
    { key: "id", label: "ID", editable: false, width: 150 },
    { key: "username", labelKey: "users.username", required: true },
    {
      key: "status",
      labelKey: "users.status",
      format: "status",
      editor: { type: "select", options: STATUS_OPTIONS },
    },
    {
      key: "dept_id",
      labelKey: "users.dept",
      width: 160,
      editor: { type: "asyncSelect", endpoint: "/admin/depts", labelField: "name", valueField: "id" },
    },
    {
      key: "role_ids",
      labelKey: "users.roles",
      width: 220,
      format: "tags",
      editor: {
        type: "asyncSelect",
        endpoint: "/admin/roles",
        labelField: "name",
        valueField: "id",
        multiple: true,
      },
    },
    {
      key: "allowed_entries",
      labelKey: "users.entries",
      format: "tags",
      hideInTable: true,
      editor: { type: "tags", options: [{ label: "admin", value: "admin" }] },
    },
    {
      key: "password",
      labelKey: "users.password",
      format: "password",
      hideInTable: true,
      onlyCreate: true,
      editor: { type: "password" },
    },
  ],
  initialValues: { status: "active", role_ids: [], allowed_entries: ["admin"] },
  toBody: (values, { mode }) => ({
    username: values.username,
    ...(mode === "create" && values.password ? { password: values.password } : {}),
    status: values.status || "active",
    dept_id: orUndefined(values.dept_id),
    role_ids: asArray(values.role_ids),
    allowed_entries: asArray(values.allowed_entries).length ? asArray(values.allowed_entries) : ["admin"],
  }),
};

export const rolesResource: CrudResource = {
  key: "system.roles",
  titleKey: "roles.title",
  listPath: "/admin/roles",
  writePath: "/admin/roles",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: { ...BASE },
  columns: [
    { key: "id", label: "ID", editable: false, width: 150 },
    { key: "name", labelKey: "roles.name", required: true },
    {
      key: "permissions",
      labelKey: "roles.permissions",
      required: true,
      format: "tags",
      editor: { type: "permissionCodes", multiple: true },
    },
    {
      key: "menu_ids",
      labelKey: "roles.menus",
      format: "number",
      display: (row) => `${asArray(row.menu_ids).length}`,
      editor: { type: "menuTree" },
    },
    { key: "remark", labelKey: "roles.remark" },
  ],
  initialValues: { permissions: [], menu_ids: [] },
  toBody: (values) => ({
    id: values.id || undefined,
    name: values.name,
    permissions: asArray(values.permissions),
    menu_ids: asArray(values.menu_ids),
    remark: orNull(values.remark),
  }),
};

export const menusResource: CrudResource = {
  key: "system.menus",
  titleKey: "menus.title",
  listPath: "/admin/menus",
  writePath: "/admin/menus",
  idField: "id",
  pageSize: 50,
  searchable: true,
  capabilities: { ...BASE },
  columns: [
    { key: "id", label: "ID", editable: false, width: 190 },
    {
      key: "parent_id",
      labelKey: "menus.parent",
      width: 160,
      editor: { type: "asyncSelect", endpoint: "/admin/menus", labelField: "title", valueField: "id" },
    },
    { key: "title", labelKey: "menus.titleLabel", required: true, width: 150 },
    {
      key: "title_i18n_en",
      labelKey: "menus.englishTitle",
      width: 160,
      display: (row) =>
        (row.title_i18n as Record<string, string> | undefined)?.["en-US"] ?? "",
    },
    { key: "path", labelKey: "menus.path", width: 160 },
    { key: "component_key", labelKey: "menus.componentKey", width: 180 },
    { key: "permission", labelKey: "menus.permission", width: 190 },
    {
      key: "menu_type",
      labelKey: "menus.type",
      width: 100,
      required: true,
      format: "status",
      editor: {
        type: "select",
        options: [
          { labelKey: "menus.dir", value: "dir" },
          { labelKey: "menus.menu", value: "menu" },
          { labelKey: "menus.button", value: "button" },
        ],
      },
    },
    { key: "sort", labelKey: "menus.sort", format: "number", width: 80, editor: { type: "number" } },
    { key: "visible", labelKey: "menus.visible", format: "boolean", width: 80, editor: { type: "switch" } },
  ],
  initialValues: { menu_type: "menu", sort: 0, visible: true },
  prepareInitial: (row) => ({
    ...row,
    title_i18n_en: (row.title_i18n as Record<string, string> | undefined)?.["en-US"] ?? "",
  }),
  toBody: (values) => ({
    id: values.id || "",
    parent_id: orNull(values.parent_id),
    title: values.title,
    title_i18n: {
      "zh-CN": text(values.title),
      "en-US": text(values.title_i18n_en || values.title),
    },
    path: orNull(values.path),
    component_key: orNull(values.component_key),
    permission: orNull(values.permission),
    menu_type: values.menu_type || "menu",
    sort: Number(values.sort ?? 0),
    visible: values.visible ?? true,
    owner_id: orNull(values.owner_id),
  }),
};

export const deptsResource: CrudResource = {
  key: "system.depts",
  titleKey: "depts.title",
  listPath: "/admin/depts",
  writePath: "/admin/depts",
  idField: "id",
  pageSize: 50,
  searchable: true,
  capabilities: { ...BASE },
  columns: [
    { key: "id", label: "ID", editable: false, width: 190 },
    {
      key: "parent_id",
      labelKey: "depts.parent",
      editor: { type: "asyncSelect", endpoint: "/admin/depts", labelField: "name", valueField: "id" },
    },
    { key: "name", labelKey: "depts.name", required: true },
    { key: "sort", labelKey: "depts.sort", format: "number", editor: { type: "number" } },
    {
      key: "status",
      labelKey: "depts.status",
      format: "status",
      editor: {
        type: "select",
        options: [
          { labelKey: "depts.active", value: "active" },
          { labelKey: "depts.disabled", value: "disabled" },
        ],
      },
    },
  ],
  initialValues: { status: "active", sort: 0 },
  toBody: (values) => ({
    id: values.id || undefined,
    parent_id: orNull(values.parent_id),
    name: values.name,
    sort: Number(values.sort ?? 0),
    status: values.status || "active",
  }),
};

export const dictTypesResource: CrudResource = {
  key: "system.dicts.types",
  titleKey: "dicts.types",
  listPath: "/admin/dict-types",
  writePath: "/admin/dict-types",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: { ...BASE },
  columns: [
    { key: "id", label: "ID", editable: false, width: 190 },
    { key: "code", labelKey: "dicts.code", required: true },
    { key: "name", labelKey: "dicts.name", required: true },
  ],
};

export const dictItemsResource: CrudResource = {
  key: "system.dicts.items",
  titleKey: "dicts.items",
  listPath: "/admin/dict-items",
  writePath: "/admin/dict-items",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: { ...BASE },
  columns: [
    { key: "id", label: "ID", editable: false, width: 190 },
    {
      key: "type_code",
      labelKey: "dicts.typeCode",
      required: true,
      editor: {
        type: "asyncSelect",
        endpoint: "/admin/dict-types",
        labelField: "code",
        valueField: "code",
      },
    },
    { key: "label", labelKey: "dicts.label", required: true },
    {
      key: "label_i18n_en",
      labelKey: "dicts.labelEn",
      display: (row) => (row.label_i18n as Record<string, string> | undefined)?.["en-US"] ?? "",
    },
    { key: "value", labelKey: "dicts.value", required: true },
    { key: "sort", labelKey: "dicts.sort", format: "number", editor: { type: "number" } },
  ],
  initialValues: { sort: 0 },
  prepareInitial: (row) => ({
    ...row,
    label_i18n_en: (row.label_i18n as Record<string, string> | undefined)?.["en-US"] ?? "",
  }),
  toBody: (values) => ({
    id: values.id || "",
    type_code: values.type_code,
    label: values.label,
    label_i18n: {
      "zh-CN": text(values.label),
      "en-US": text(values.label_i18n_en || values.label),
    },
    value: values.value,
    sort: Number(values.sort ?? 0),
  }),
};

export const paramsResource: CrudResource = {
  key: "system.params",
  titleKey: "params.title",
  listPath: "/admin/params",
  writePath: "/admin/params",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: { ...BASE },
  columns: [
    { key: "id", label: "ID", editable: false, width: 150 },
    { key: "key", labelKey: "params.key", required: true },
    { key: "value", labelKey: "params.value", required: true },
    { key: "remark", labelKey: "params.remark" },
  ],
  toBody: (values) => ({
    id: values.id || undefined,
    key: values.key,
    value: values.value,
    remark: orNull(values.remark),
  }),
};

const ownerColumn: ColumnDef = {
  key: "owner_id",
  labelKey: "orders.owner",
  editor: { type: "asyncSelect", endpoint: "/admin/users", labelField: "username", valueField: "id" },
};

const deptColumn: ColumnDef = {
  key: "dept_id",
  labelKey: "orders.dept",
  editor: { type: "asyncSelect", endpoint: "/admin/depts", labelField: "name", valueField: "id" },
};

export const ordersResource: CrudResource = {
  key: "biz.orders",
  titleKey: "orders.title",
  listPath: "/admin/orders",
  writePath: "/admin/orders",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: { ...SOFT_CAPABILITIES },
  columns: [
    { key: "id", label: "ID", editable: false, width: 190 },
    { key: "title", labelKey: "orders.fieldTitle", required: true },
    { key: "qty", labelKey: "orders.qty", required: true, format: "number", editor: { type: "number", min: 0 } },
    ownerColumn,
    { key: "site", labelKey: "orders.site" },
    deptColumn,
  ],
  initialValues: { qty: 1 },
  toBody: (values) => ({
    id: values.id || undefined,
    title: values.title,
    qty: Number(values.qty ?? 0),
    owner_id: orNull(values.owner_id),
    site: orNull(values.site),
    dept_id: orNull(values.dept_id),
    version: values.version,
  }),
};

const customerSelect: FieldEditor = {
  type: "asyncSelect",
  endpoint: "/admin/customers",
  labelField: "name",
  valueField: "id",
};

export const crmCustomersResource: CrudResource = {
  key: "biz.crm.customers",
  titleKey: "crm.customers",
  listPath: "/admin/customers",
  writePath: "/admin/customers",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: { ...SOFT_CAPABILITIES },
  columns: [
    { key: "id", label: "ID", editable: false, width: 190 },
    { key: "name", labelKey: "crm.name", required: true },
    { key: "industry", labelKey: "crm.industry" },
    { ...ownerColumn, labelKey: "crm.owner" },
    { ...deptColumn, labelKey: "crm.dept" },
    {
      key: "status",
      labelKey: "common.status",
      format: "status",
      editor: {
        type: "select",
        options: [
          { labelKey: "users.active", value: "active" },
          { labelKey: "users.disabled", value: "inactive" },
        ],
      },
    },
  ],
  initialValues: { status: "active" },
  toBody: (values) => ({
    id: values.id || undefined,
    name: values.name,
    industry: orNull(values.industry),
    owner_id: orNull(values.owner_id),
    dept_id: orNull(values.dept_id),
    status: values.status || "active",
    version: values.version,
  }),
};

export const crmContactsResource: CrudResource = {
  key: "biz.crm.contacts",
  titleKey: "crm.contacts",
  listPath: "/admin/contacts",
  writePath: "/admin/contacts",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: { ...SOFT_CAPABILITIES },
  columns: [
    { key: "id", label: "ID", editable: false, width: 190 },
    { key: "customer_id", labelKey: "crm.customerId", required: true, editor: customerSelect },
    { key: "name", labelKey: "crm.name", required: true },
    { key: "phone", labelKey: "crm.phone" },
    { key: "email", labelKey: "crm.email" },
  ],
  toBody: (values) => ({
    id: values.id || undefined,
    customer_id: values.customer_id,
    name: values.name,
    phone: orNull(values.phone),
    email: orNull(values.email),
    version: values.version,
  }),
};

export const crmOpportunitiesResource: CrudResource = {
  key: "biz.crm.opportunities",
  titleKey: "crm.opportunities",
  listPath: "/admin/opportunities",
  writePath: "/admin/opportunities",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: { ...SOFT_CAPABILITIES },
  columns: [
    { key: "id", label: "ID", editable: false, width: 190 },
    { key: "customer_id", labelKey: "crm.customerId", required: true, editor: customerSelect },
    { key: "title", labelKey: "crm.title", required: true },
    { key: "amount", labelKey: "crm.amount", format: "number", editor: { type: "number", min: 0 } },
    { key: "stage", labelKey: "crm.stage" },
    { ...ownerColumn, labelKey: "crm.owner" },
    { ...deptColumn, labelKey: "crm.dept" },
  ],
  initialValues: { amount: 0, stage: "qualify" },
  toBody: (values) => ({
    id: values.id || undefined,
    customer_id: values.customer_id,
    title: values.title,
    amount: Number(values.amount ?? 0),
    stage: values.stage || "qualify",
    owner_id: orNull(values.owner_id),
    dept_id: orNull(values.dept_id),
    version: values.version,
  }),
};

export const crmActivitiesResource: CrudResource = {
  key: "biz.crm.activities",
  titleKey: "crm.activities",
  listPath: "/admin/activities",
  writePath: "/admin/activities",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: { ...SOFT_CAPABILITIES },
  columns: [
    { key: "id", label: "ID", editable: false, width: 190 },
    { key: "customer_id", labelKey: "crm.customerId", editor: customerSelect },
    {
      key: "opportunity_id",
      labelKey: "crm.opportunityId",
      editor: {
        type: "asyncSelect",
        endpoint: "/admin/opportunities",
        labelField: "title",
        valueField: "id",
      },
    },
    { key: "kind", labelKey: "crm.kind" },
    { key: "subject", labelKey: "crm.subject", required: true },
    { key: "due_at", labelKey: "crm.dueAt" },
    { ...ownerColumn, labelKey: "crm.owner" },
  ],
  initialValues: { kind: "call" },
  toBody: (values) => ({
    id: values.id || undefined,
    customer_id: orNull(values.customer_id),
    opportunity_id: orNull(values.opportunity_id),
    kind: values.kind || "call",
    subject: values.subject,
    due_at: orNull(values.due_at),
    owner_id: orNull(values.owner_id),
    version: values.version,
  }),
};

export const crmProductsResource: CrudResource = {
  key: "biz.crm.products",
  titleKey: "crm.products",
  listPath: "/admin/products",
  writePath: "/admin/products",
  idField: "id",
  pageSize: 20,
  searchable: true,
  capabilities: { ...SOFT_CAPABILITIES },
  columns: [
    { key: "id", label: "ID", editable: false, width: 190 },
    { key: "sku", labelKey: "crm.sku", required: true },
    { key: "name", labelKey: "crm.name", required: true },
    { key: "price", labelKey: "crm.price", format: "number", editor: { type: "number", min: 0 } },
    { key: "unit", labelKey: "crm.unit" },
  ],
  initialValues: { price: 0, unit: "ea" },
  toBody: (values) => ({
    id: values.id || undefined,
    sku: values.sku,
    name: values.name,
    price: Number(values.price ?? 0),
    unit: values.unit || "ea",
    version: values.version,
  }),
};

export const crudResources: Record<string, CrudResource> = {
  "system.users": usersResource,
  "system.roles": rolesResource,
  "system.menus": menusResource,
  "system.depts": deptsResource,
  "system.dicts": dictTypesResource,
  "system.params": paramsResource,
  "biz.orders": ordersResource,
  "biz.crm.customers": crmCustomersResource,
  "biz.crm.contacts": crmContactsResource,
  "biz.crm.opportunities": crmOpportunitiesResource,
  "biz.crm.activities": crmActivitiesResource,
  "biz.crm.products": crmProductsResource,
};

export type PageKind =
  | "crud"
  | "dicts"
  | "dashboard"
  | "monitor"
  | "jobs"
  | "files"
  | "profile"
  | "sessions"
  | "login-logs"
  | "audit"
  | "unknown";

export const pageKindByComponentKey: Record<string, PageKind> = {
  "system.users": "crud",
  "system.roles": "crud",
  "system.menus": "crud",
  "system.depts": "crud",
  "system.dicts": "dicts",
  "system.params": "crud",
  "monitor.sessions": "sessions",
  "monitor.login_logs": "login-logs",
  "monitor.audit": "audit",
  "monitor.server": "monitor",
  "ops.jobs": "jobs",
  "ops.files": "files",
  "biz.orders": "crud",
  "biz.crm.customers": "crud",
  "biz.crm.contacts": "crud",
  "biz.crm.opportunities": "crud",
  "biz.crm.activities": "crud",
  "biz.crm.products": "crud",
  dashboard: "dashboard",
  profile: "profile",
};

export function pageKind(componentKey: string): PageKind {
  return pageKindByComponentKey[componentKey] ?? "unknown";
}

export function columnLabel(column: ColumnDef, t: Translator): string {
  if (column.label) return column.label;
  return column.labelKey ? t(column.labelKey) : column.key;
}

export function editorLabel(option: SelectOption, t: Translator): string {
  if (option.label) return option.label;
  return option.labelKey ? t(option.labelKey) : String(option.value);
}

export function tableColumns(resource: CrudResource): ColumnDef[] {
  return resource.columns.filter((column) => !column.hideInTable);
}

export function filterableColumns(resource: CrudResource): ColumnDef[] {
  return tableColumns(resource).filter(isFilterableColumn);
}

export function isFilterableColumn(column: ColumnDef): boolean {
  if (column.filterable != null) return column.filterable;
  if (column.format === "password" || column.format === "json" || column.format === "bytes") {
    return false;
  }
  if (
    column.editor?.type === "password" ||
    column.editor?.type === "menuTree" ||
    column.editor?.type === "permissionCodes" ||
    column.editor?.type === "tags" ||
    column.editor?.type === "asyncSelect"
  ) {
    return false;
  }
  return true;
}

export function formColumns(resource: CrudResource, mode: "create" | "edit"): ColumnDef[] {
  return resource.columns.filter((column) => {
    if (column.hideInForm) return false;
    if (column.editable === false) return false;
    if (column.onlyCreate && mode === "edit") return false;
    return true;
  });
}

export function defaultVisibleColumns(resource: CrudResource): string[] {
  return tableColumns(resource).map((column) => column.key);
}

/** System CRUD routes map to their plugin permission prefixes; business CRUD uses its resource id. */
export function resourcePermissionPrefix(resourceName: string): string {
  switch (resourceName) {
    case "users":
      return "system.user";
    case "roles":
      return "system.role";
    case "menus":
      return "system.menu";
    case "depts":
      return "system.dept";
    case "dict-types":
    case "dict-items":
      return "system.dict";
    case "params":
      return "system.param";
    case "job-schedules":
      return "task.schedule";
    case "jobs":
      return "task";
    default:
      return resourceName;
  }
}

export function hasPermission(
  permissions: readonly string[] | null | undefined,
  prefix: string,
  action: string,
): boolean {
  const list = permissions ?? [];
  return list.includes("*") || list.includes(`${prefix}.${action}`);
}
