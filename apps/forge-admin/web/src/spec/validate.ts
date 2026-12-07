import {
  ADMIN_SCHEMA_CHECKSUM,
  ADMIN_SCHEMA_VERSION,
  RESOURCE_IDS,
  type ResourceId,
} from "./generated";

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

export interface AdminFieldSpec {
  key: string;
  kind: FieldKind;
  nullable: boolean;
  list: FieldVisibility;
  form: FieldVisibility;
  detail: FieldVisibility;
  filterable: boolean;
  sortable: boolean;
  searchable: boolean;
  exportable: boolean;
  importable: boolean;
  read_permission?: string | null;
  write_permission?: string | null;
}

export interface AdminActionSpec {
  name: string;
  kind: "record" | "bulk" | "page";
  permission?: string | null;
  visible?: boolean;
  confirm?: boolean;
  require_audit?: boolean;
  require_idempotency?: boolean;
  transactional?: boolean;
}

export interface AdminViewSpec {
  kind: string;
  enabled: boolean;
  component_key?: string | null;
  fields?: string[];
}

export interface AdminResourceSpec {
  id: string;
  route_prefix?: string | null;
  version: number;
  owner_id: string;
  permissions: {
    access: string;
    create?: string | null;
    update?: string | null;
    delete?: string | null;
  };
  fields: AdminFieldSpec[];
  views: {
    list: AdminViewSpec;
    create: AdminViewSpec;
    edit: AdminViewSpec;
    detail: AdminViewSpec;
  };
  actions: AdminActionSpec[];
  filters?: unknown[];
  relations?: unknown[];
}

export interface AdminSchemaDocument {
  schema_version: number;
  checksum: string;
  resources: AdminResourceSpec[];
}

const KNOWN_IDS = new Set<string>(RESOURCE_IDS);

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function fail(message: string): never {
  throw new Error(`invalid admin schema: ${message}`);
}

/**
 * Decode and validate an Admin Stable v1 schema document.
 * Rejects unknown major versions and duplicate resource IDs.
 */
export function decodeAdminSchema(value: unknown): AdminSchemaDocument {
  if (!isObject(value)) {
    fail("document must be an object");
  }
  const schemaVersion = value.schema_version;
  if (typeof schemaVersion !== "number" || !Number.isInteger(schemaVersion)) {
    fail("schema_version must be an integer");
  }
  if (schemaVersion !== ADMIN_SCHEMA_VERSION) {
    fail(
      `unsupported schema_version ${schemaVersion}; expected ${ADMIN_SCHEMA_VERSION}`,
    );
  }
  const checksum = value.checksum;
  if (typeof checksum !== "string" || checksum.length === 0) {
    fail("checksum must be a non-empty string");
  }
  const resources = value.resources;
  if (!Array.isArray(resources)) {
    fail("resources must be an array");
  }

  const seen = new Set<string>();
  const decoded: AdminResourceSpec[] = [];
  for (const item of resources) {
    if (!isObject(item)) {
      fail("resource entry must be an object");
    }
    const id = item.id;
    if (typeof id !== "string" || id.length === 0) {
      fail("resource.id must be a non-empty string");
    }
    if (seen.has(id)) {
      fail(`duplicate resource id: ${id}`);
    }
    seen.add(id);
    decoded.push(item as unknown as AdminResourceSpec);
  }

  return {
    schema_version: schemaVersion,
    checksum,
    resources: decoded,
  };
}

/** True when `id` is a generated ResourceId from the committed artifact. */
export function isResourceId(id: string): id is ResourceId {
  return KNOWN_IDS.has(id);
}

/** Assert the document checksum matches the generated artifact checksum. */
export function assertChecksumMatchesArtifact(doc: AdminSchemaDocument): void {
  if (doc.checksum !== ADMIN_SCHEMA_CHECKSUM) {
    fail(
      `checksum mismatch: document=${doc.checksum} artifact=${ADMIN_SCHEMA_CHECKSUM}`,
    );
  }
}
