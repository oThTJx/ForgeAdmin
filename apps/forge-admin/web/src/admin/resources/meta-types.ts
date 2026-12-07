/** Mirror of authorized `/admin/meta` projection (subset used by the core). */
export type AdminMetaField = {
  key: string;
  kind: string;
  list: string;
  form: string;
  detail: string;
  filterable: boolean;
  sortable: boolean;
  searchable: boolean;
  exportable: boolean;
  importable: boolean;
};

export type AdminMetaAction = {
  name: string;
  kind: string;
  visible: boolean;
  accessible: boolean;
  confirm?: boolean;
  require_audit?: boolean;
  require_idempotency?: boolean;
};

export type AdminMetaRelation = {
  name: string;
  kind: string;
  target_resource: string;
  readable: boolean;
  writable: boolean;
};

export type AdminMetaResource = {
  id: string;
  owner_id: string;
  access_permission: string;
  fields: AdminMetaField[];
  views: {
    list: string[];
    create: string[];
    edit: string[];
    detail: string[];
  };
  filters: { key: string; field: string }[];
  relations: AdminMetaRelation[];
  actions: AdminMetaAction[];
  import_fields: string[];
  export_fields: string[];
};

export type AdminMetaDocument = {
  schema_version: number;
  /** Principal-projected meta body checksum (varies with field ACL). */
  checksum: string;
  /**
   * Full Admin schema artifact checksum (same as `admin-schema.json` /
   * `ADMIN_SCHEMA_CHECKSUM`). Prefer this for shell drift detection.
   */
  artifact_checksum?: string;
  resources: AdminMetaResource[];
};
