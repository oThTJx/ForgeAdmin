/**
 * Derive Admin list/form metadata from the Stable v1 Admin schema.
 * Labels come from i18n keys `${resource.id}.title` / `${resource.id}.${field.key}`.
 */

export type FieldVisibility = "hidden" | "read_only" | "read_write";

export type FieldKind =
  | "text"
  | "int"
  | "float"
  | "bool"
  | "timestamp"
  | "date"
  | "json"
  | "uuid"
  | "decimal"
  | "enum";

export type EditorType =
  | "text"
  | "password"
  | "textarea"
  | "number"
  | "switch"
  | "select"
  | "datetime"
  | "asyncSelect"
  | "permissionCode"
  | "permissionTree"
  | "dataScope"
  | "deptTree"
  | "componentKey"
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
  endpoint?: string;
  labelField?: string;
  valueField?: string;
  /** Async option page size; defaults to 50 when omitted. */
  limit?: number;
  min?: number;
  precision?: number;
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

export type DerivedColumn = {
  key: string;
  labelKey: string;
  required?: boolean;
  editable?: boolean;
  /** Password-style: only shown when creating. */
  onlyCreate?: boolean;
  hideInTable?: boolean;
  hideInForm?: boolean;
  filterable?: boolean;
  editor?: FieldEditor;
  format?: ColumnFormat;
  width?: number;
  display?: (row: Record<string, unknown>) => unknown;
};

export type CellRenderer = (
  value: unknown,
  record: Record<string, unknown>,
) => unknown;

export type ResourceFieldOverride = {
  editor?: FieldEditor;
  format?: ColumnFormat;
  hideInTable?: boolean;
  hideInForm?: boolean;
  filterable?: boolean;
  onlyCreate?: boolean;
  required?: boolean;
  width?: number;
  display?: (row: Record<string, unknown>) => unknown;
  labelKey?: string;
};

export type ResourceOverride = {
  /** Wins over derived list/write paths. */
  routes?: { listPath?: string; writePath?: string };
  /** Wins over `${resource.id}.title`. */
  titleKey?: string;
  cells?: Record<string, CellRenderer>;
  fields?: Record<string, ResourceFieldOverride>;
  /** Fields allowed to fall back to the raw key in i18n coverage. */
  untranslated?: string[];
  /** Extra columns not present in the schema (e.g. create-only password). */
  extraColumns?: DerivedColumn[];
};

export type ResourceOverrides = Record<string, ResourceOverride>;

export type SchemaField = {
  key: string;
  kind: FieldKind | string;
  nullable?: boolean;
  list: FieldVisibility | string;
  form: FieldVisibility | string;
  detail: FieldVisibility | string;
  filterable?: boolean;
  validation?: {
    enum_values?: string[];
  } | null;
  editor?: FieldEditor | string | null;
  labels?: unknown;
};

export type SchemaResource = {
  id: string;
  route_prefix?: string | null;
  fields: SchemaField[];
  identity?: { primary_key?: string | null };
  permissions?: {
    access?: string;
    create?: string | null;
    update?: string | null;
    delete?: string | null;
  };
  relations?: SchemaRelation[];
};

export type SchemaRelation = {
  name: string;
  kind: "belongs_to" | "has_many" | "has_one" | string;
  local_key: string;
  remote_key: string;
  target_resource: string;
  label_field?: string | null;
  readable?: boolean;
};

export type AdminSchemaArtifact = {
  schema_version: number;
  checksum?: string;
  resources: SchemaResource[];
};

export type ResourceMeta = {
  id: string;
  titleKey: string;
  listPath: string;
  writePath: string;
  idField: string;
  columns: DerivedColumn[];
  searchable: boolean;
  create: boolean;
  update: boolean;
  delete: boolean;
  softDelete: boolean;
  untranslated: string[];
  cells: Record<string, CellRenderer>;
  relations: SchemaRelation[];
};

const EDITOR_TYPES = new Set<EditorType>([
  "text",
  "password",
  "textarea",
  "number",
  "switch",
  "select",
  "datetime",
  "asyncSelect",
  "permissionCode",
  "permissionTree",
  "dataScope",
  "deptTree",
  "componentKey",
  "tags",
]);

const INTERNAL_STORAGE_FIELDS = new Set([
  "id",
  "version",
  "deleted",
  "attrs",
  "perm_version",
  // Tenant scope comes from the platform tenant switcher, never a free-text field.
  "tenant_id",
]);

export function isEditorType(value: string): value is EditorType {
  return EDITOR_TYPES.has(value as EditorType);
}

function defaultPaths(
  id: string,
  routePrefix?: string | null,
): { listPath: string; writePath: string } {
  if (routePrefix) {
    return { listPath: routePrefix, writePath: routePrefix };
  }
  const leaf = id.includes(".") ? id.slice(id.lastIndexOf(".") + 1) : id;
  const slug = leaf.replaceAll("_", "-");
  const path = `/admin/${slug}`;
  return { listPath: path, writePath: path };
}

function editorFromKind(field: SchemaField): FieldEditor | undefined {
  const enums = field.validation?.enum_values ?? [];
  if (enums.length > 0) {
    return {
      type: "select",
      options: enums.map((value) => ({ value, label: value })),
    };
  }
  switch (field.kind) {
    case "bool":
      return { type: "switch" };
    case "int":
    case "float":
    case "decimal":
      return { type: "number" };
    case "json":
      return { type: "textarea", rows: 4 };
    case "timestamp":
    case "date":
      return { type: "datetime" };
    case "text":
    case "uuid":
    case "enum":
    default:
      return { type: "text" };
  }
}

function formatFromKind(kind: string): ColumnFormat | undefined {
  switch (kind) {
    case "bool":
      return "boolean";
    case "int":
    case "float":
    case "decimal":
      return "number";
    case "json":
      return "json";
    case "timestamp":
    case "date":
      return "datetime";
    default:
      return undefined;
  }
}

function parseExplicitEditor(raw: SchemaField["editor"]): FieldEditor | undefined {
  if (!raw) return undefined;
  if (typeof raw === "string") {
    return isEditorType(raw) ? { type: raw } : undefined;
  }
  if (typeof raw === "object" && raw && "type" in raw && isEditorType(String(raw.type))) {
    return raw as FieldEditor;
  }
  return undefined;
}

function deriveColumn(
  resourceId: string,
  field: SchemaField,
  fieldOverride?: ResourceFieldOverride,
): DerivedColumn | null {
  if (field.list === "hidden" && field.form === "hidden") {
    return null;
  }

  const derivedEditor =
    parseExplicitEditor(field.editor) ?? editorFromKind(field);
  const overrideEditor = fieldOverride?.editor;
  const editor = overrideEditor ?? derivedEditor;
  const internal = INTERNAL_STORAGE_FIELDS.has(field.key);

  const column: DerivedColumn = {
    key: field.key,
    labelKey: fieldOverride?.labelKey ?? `${resourceId}.${field.key}`,
    required: fieldOverride?.required ?? field.nullable === false,
    editable: field.form !== "read_only" && field.form !== "hidden",
    hideInTable: fieldOverride?.hideInTable ?? (internal || field.list === "hidden"),
    hideInForm: fieldOverride?.hideInForm ?? (internal || field.form === "hidden"),
    filterable: fieldOverride?.filterable ?? (internal ? false : field.filterable),
    editor: field.form === "hidden" ? undefined : editor,
    format: fieldOverride?.format ?? formatFromKind(String(field.kind)),
  };

  if (fieldOverride?.onlyCreate) {
    column.onlyCreate = true;
  }
  if (fieldOverride?.width != null) {
    column.width = fieldOverride.width;
  }
  if (fieldOverride?.display) {
    column.display = fieldOverride.display;
  }

  return column;
}

/**
 * Derive one ResourceMeta per schema resource. Overrides win over derivation.
 */
export function deriveResources(
  spec: AdminSchemaArtifact,
  overrides: ResourceOverrides = {},
): ResourceMeta[] {
  return spec.resources.map((resource) => {
    const ov = overrides[resource.id] ?? {};
    const paths = {
      ...defaultPaths(resource.id, resource.route_prefix),
      ...ov.routes,
    };

    const columns: DerivedColumn[] = [];
    for (const field of resource.fields) {
      const col = deriveColumn(resource.id, field, ov.fields?.[field.key]);
      if (col) columns.push(col);
    }
    if (ov.extraColumns?.length) {
      columns.push(...ov.extraColumns);
    }

    const actions = {
      create: Boolean(resource.permissions?.create ?? true),
      update: Boolean(resource.permissions?.update ?? true),
      delete: Boolean(resource.permissions?.delete ?? true),
    };
    // Schema often leaves create/update/delete null; treat null as enabled when access exists.
    const enabled = (value: string | null | undefined, fallback: boolean) =>
      value === undefined ? fallback : value !== null ? true : false;

    return {
      id: resource.id,
      titleKey: ov.titleKey ?? `${resource.id}.title`,
      listPath: paths.listPath,
      writePath: paths.writePath,
      idField: resource.identity?.primary_key ?? "id",
      columns,
      searchable: resource.fields.some((f) => f.filterable || f.list !== "hidden"),
      create: enabled(resource.permissions?.create ?? null, actions.create),
      update: enabled(resource.permissions?.update ?? null, actions.update),
      delete: enabled(resource.permissions?.delete ?? null, actions.delete),
      softDelete: resource.fields.some((f) => f.key === "deleted" || f.key === "version"),
      untranslated: ov.untranslated ?? [],
      cells: ov.cells ?? {},
      relations: resource.relations ?? [],
    };
  });
}
