import type { Translator } from "@/core/platform/i18n";
import adminSchema from "@/spec/admin-schema.json";
import {
  deriveResources,
  type AdminSchemaArtifact,
  type DerivedColumn,
  type EditorType as DerivedEditorType,
  type FieldEditor as DerivedFieldEditor,
  type ResourceMeta,
  type SchemaRelation,
} from "@/core/resources/derive";
import {
  I18N_NAMESPACE_ALIAS,
  RESOURCE_BEHAVIORS,
  RESOURCE_OVERRIDES,
  SCHEMA_TO_MENU_KEY,
} from "@/core/resources/overrides";

export type EditorType = DerivedEditorType;

export type SelectOption = {
  value: string | number;
  label?: string;
  labelKey?: string;
};

export type FieldEditor = DerivedFieldEditor;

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
  editable?: boolean;
  onlyCreate?: boolean;
  hideInTable?: boolean;
  hideInForm?: boolean;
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
  versionField?: string;
};

export type CrudResource = {
  key: string;
  schemaId: string;
  titleKey: string;
  listPath: string;
  writePath: string;
  idField: string;
  pageSize: number;
  searchable: boolean;
  capabilities: CrudCapabilities;
  columns: ColumnDef[];
  relations: SchemaRelation[];
  initialValues?: Record<string, unknown>;
  prepareInitial?: (row: Record<string, unknown>) => Record<string, unknown>;
  toBody?: (
    values: Record<string, unknown>,
    ctx: { mode: "create" | "edit"; row?: Record<string, unknown> },
  ) => Record<string, unknown>;
  resetPasswordPath?: (id: string) => string;
};

function aliasI18nKey(resourceId: string, suffix: string): string {
  const ns = I18N_NAMESPACE_ALIAS[resourceId] ?? resourceId;
  return `${ns}.${suffix}`;
}

function columnFromDerived(resourceId: string, col: DerivedColumn): ColumnDef {
  const labelKey = col.labelKey.startsWith(`${resourceId}.`)
    ? aliasI18nKey(resourceId, col.labelKey.slice(resourceId.length + 1))
    : col.labelKey;
  return {
    key: col.key,
    labelKey,
    required: col.required,
    editable: col.editable,
    onlyCreate: col.onlyCreate,
    hideInTable: col.hideInTable,
    hideInForm: col.hideInForm,
    filterable: col.filterable,
    editor: col.editor,
    format: col.format,
    width: col.width,
    display: col.display,
  };
}

function toCrudResource(meta: ResourceMeta): CrudResource {
  const behavior = RESOURCE_BEHAVIORS[meta.id] ?? {};
  const hasDeleted = meta.columns.some((c) => c.key === "deleted");
  const hasVersion = meta.columns.some((c) => c.key === "version");
  return {
    key: meta.id,
    schemaId: meta.id,
    // Prefer override/schema titleKey (already a full i18n path when overridden).
    titleKey: meta.titleKey.includes(".")
      ? meta.titleKey
      : aliasI18nKey(meta.id, "title"),
    listPath: meta.listPath,
    writePath: meta.writePath,
    idField: meta.idField,
    pageSize: behavior.pageSize ?? 20,
    searchable: meta.searchable,
    capabilities: {
      create: meta.create,
      edit: meta.update,
      delete: meta.delete,
      softDelete: behavior.softDelete ?? hasDeleted,
      excel: behavior.excel ?? false,
      batchDelete: behavior.batchDelete ?? false,
      versionField: behavior.versionField ?? (hasVersion ? "version" : undefined),
    },
    columns: meta.columns.map((c) => columnFromDerived(meta.id, c)),
    relations: meta.relations,
    initialValues: behavior.initialValues,
    prepareInitial: behavior.prepareInitial,
    toBody: behavior.toBody,
    resetPasswordPath: behavior.resetPasswordPath,
  };
}

let cachedCrudResources: Record<string, CrudResource> | null = null;

function buildCrudResources(): Record<string, CrudResource> {
  const derived = deriveResources(
    adminSchema as AdminSchemaArtifact,
    RESOURCE_OVERRIDES,
  );
  const bySchemaId: Record<string, CrudResource> = {};
  for (const meta of derived) {
    bySchemaId[meta.id] = toCrudResource(meta);
  }
  const resources: Record<string, CrudResource> = { ...bySchemaId };
  for (const [schemaId, menuKey] of Object.entries(SCHEMA_TO_MENU_KEY)) {
    const resource = bySchemaId[schemaId];
    if (resource) {
      resources[menuKey] = { ...resource, key: menuKey, schemaId };
    }
  }
  return resources;
}

/** First call runs `deriveResources`; later calls reuse the memoized map. */
export function getCrudResources(): Record<string, CrudResource> {
  if (!cachedCrudResources) {
    cachedCrudResources = buildCrudResources();
  }
  return cachedCrudResources;
}

/** Schema id and menu/component aliases → CRUD resource (lazy). */
export const crudResources: Record<string, CrudResource> = new Proxy(
  {} as Record<string, CrudResource>,
  {
    get(_target, prop) {
      if (typeof prop !== "string") return undefined;
      return getCrudResources()[prop];
    },
    has(_target, prop) {
      return typeof prop === "string" && prop in getCrudResources();
    },
    ownKeys() {
      return Reflect.ownKeys(getCrudResources());
    },
    getOwnPropertyDescriptor(_target, prop) {
      if (typeof prop !== "string") return undefined;
      const value = getCrudResources()[prop];
      if (value === undefined) return undefined;
      return {
        configurable: true,
        enumerable: true,
        value,
        writable: false,
      };
    },
  },
);

function lazyResource(
  primary: string,
  fallback?: string,
): CrudResource {
  return new Proxy({} as CrudResource, {
    get(_target, prop) {
      const map = getCrudResources();
      const resource = map[primary] ?? (fallback ? map[fallback] : undefined);
      if (!resource) return undefined;
      const value = Reflect.get(resource, prop, resource);
      return typeof value === "function" ? value.bind(resource) : value;
    },
    has(_target, prop) {
      const map = getCrudResources();
      const resource = map[primary] ?? (fallback ? map[fallback] : undefined);
      return resource ? prop in resource : false;
    },
    ownKeys() {
      const map = getCrudResources();
      const resource = map[primary] ?? (fallback ? map[fallback] : undefined);
      return resource ? Reflect.ownKeys(resource) : [];
    },
    getOwnPropertyDescriptor(_target, prop) {
      const map = getCrudResources();
      const resource = map[primary] ?? (fallback ? map[fallback] : undefined);
      return resource
        ? Object.getOwnPropertyDescriptor(resource, prop)
        : undefined;
    },
  });
}

export const usersResource = lazyResource("system.users");
export const rolesResource = lazyResource("system.roles");
export const deptsResource = lazyResource("system.depts");
export const dictTypesResource = lazyResource("system.dict_types");
export const dictItemsResource = lazyResource("system.dict_items");
export const paramsResource = lazyResource("system.params");
export const ordersResource = lazyResource("biz.orders", "orders");
export const messagingTemplatesResource = lazyResource(
  "ops.messaging.templates",
  "messaging.templates",
);
export const crmCustomersResource = lazyResource(
  "biz.crm.customers",
  "customers",
);
export const crmContactsResource = lazyResource("biz.crm.contacts", "contacts");
export const crmOpportunitiesResource = lazyResource(
  "biz.crm.opportunities",
  "opportunities",
);
export const crmActivitiesResource = lazyResource(
  "biz.crm.activities",
  "activities",
);
export const crmProductsResource = lazyResource("biz.crm.products", "products");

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
  "system.tenants": "crud",
  "system.users": "crud",
  "system.roles": "crud",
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
    column.editor?.type === "permissionTree" ||
    column.editor?.type === "dataScope" ||
    column.editor?.type === "deptTree" ||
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
    case "templates":
      return "messaging.template";
    default:
      return resourceName;
  }
}

export function hasPermission(
  permissions: readonly string[] | null | undefined,
  prefix: string,
  action: string,
): boolean {
  const required = `${prefix}.${action}`;
  return (permissions ?? []).some((pattern) => {
    if (pattern === "*" || pattern === required) return true;
    // Mirror the server's `permission_pattern_covers`: only a trailing `.*`
    // wildcard is a pattern, and it must sit on a segment boundary.
    if (!pattern.endsWith(".*")) return false;
    const head = pattern.slice(0, -2);
    return head.length > 0 && required.startsWith(`${head}.`);
  });
}
