import {
  DeleteOutlined,
  EditOutlined,
  EyeOutlined,
  KeyOutlined,
  PlusOutlined,
} from "@ant-design/icons";
import {
  ProTable,
  type ProColumns,
} from "@ant-design/pro-components";
import {
  buildListQueryString,
  columnLabel,
  crudResources,
  defaultProTableOptions,
  DIALOG_WIDTHS,
  downloadBlob,
  editorLabel,
  fileToBase64,
  filterableColumns,
  formatBytes,
  formatDateTime,
  formatNumber,
  formColumns,
  hasPermission,
  isWideFormEditor,
  permissionParts,
  listFilterValues,
  listRequestFilters,
  mapCrudWriteError,
  newIdempotencyKey,
  resourcePermissionPrefix,
  tableColumns,
  type ColumnDef,
  type AuditRow,
  type CrudResource,
  type FieldEditor,
  type SelectOption,
} from "@/admin";
import { shellManifest } from "../shell/manifest";
import { useGetIdentity } from "@refinedev/core";
import {
  App,
  Button,
  Descriptions,
  Form,
  Input,
  InputNumber,
  Modal,
  Pagination,
  Select,
  Space,
  Switch,
  Table,
  Tag,
  Timeline,
  Typography,
  Tree,
  type TreeDataNode,
} from "antd";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type TdHTMLAttributes,
} from "react";
import type { ProFormInstance } from "@ant-design/pro-components";
import { useTranslation } from "react-i18next";
import { adminApi, client } from "../forge-client";
import { useListViews } from "../list-views";
import { ListViewBar } from "../list-views-bar";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import {
  ActionOverflow,
  FilterSurface,
  OverlayShell,
  ResourceListBody,
  useCompactLayout,
  type ResourceCardField,
} from "../layout/compact";
import { invalidateResourceCache } from "../shell/resource-cache";
import {
  listSurfaceBodyScrollY,
  listSurfaceEmptyText,
  listSurfaceSlotStyle,
} from "../shell/list-surface";
import { tableLoading } from "../shell/table-loading";
import {
  readListSurfaceSeed,
  useListSurface,
} from "../shell/use-list-surface";
import { buildCrudOverflowActions } from "./crud/toolbar-actions";

type Row = Record<string, unknown>;
type Mode = "create" | "edit";

function listCacheKey(listPath: string, query: string): string {
  return `${listPath}${query}`;
}
type DetailState = {
  open: boolean;
  loading: boolean;
  row: Row | null;
  audit: AuditRow[];
  related: Array<{
    name: string;
    label: string;
    rows: Row[];
    total: number;
    columns: ColumnDef[];
    idField: string;
  }>;
};

const optionCache = new Map<string, Promise<SelectOption[]>>();

const RELATION_COLUMN_PRIORITY = ["name", "title", "subject", "sku", "id"];

function relationColumns(resource: CrudResource): ColumnDef[] {
  return tableColumns(resource)
    .slice()
    .sort((left, right) => {
      const leftIndex = RELATION_COLUMN_PRIORITY.indexOf(left.key);
      const rightIndex = RELATION_COLUMN_PRIORITY.indexOf(right.key);
      const leftRank = leftIndex < 0 ? RELATION_COLUMN_PRIORITY.length : leftIndex;
      const rightRank = rightIndex < 0 ? RELATION_COLUMN_PRIORITY.length : rightIndex;
      return leftRank - rightRank;
    })
    .slice(0, 3);
}

function clearRelationCache() {
  optionCache.clear();
}

function editorOptions(editor: FieldEditor | undefined): SelectOption[] {
  return editor?.type === "select" || editor?.type === "tags" ? (editor.options ?? []) : [];
}

function filterTreeRows(
  rows: Row[],
  filters: Record<string, string | number | boolean>,
): Row[] {
  const entries = Object.entries(filters);
  if (!entries.length) return rows;
  return rows.filter((row) =>
    entries.every(([key, value]) =>
      String(row[key] ?? "").toLowerCase().includes(String(value).toLowerCase()),
    ),
  );
}

function loadRelationOptions(editor: FieldEditor): Promise<SelectOption[]> {
  if (editor.type !== "asyncSelect" || !editor.endpoint) return Promise.resolve([]);
  const key = `${editor.endpoint}|${editor.labelField ?? ""}|${editor.valueField ?? "id"}`;
  let pending = optionCache.get(key);
  if (!pending) {
    pending = client.get<{ data: unknown[] }>(`${editor.endpoint}?_limit=200`).then((body) =>
      (body.data ?? []).map((item) => {
        if (typeof item === "string") return { label: item, value: item };
        const row = item as Row;
        const value = editor.valueField ? row[editor.valueField] : row.id;
        const label = editor.labelField ? row[editor.labelField] : value;
        return {
          value: (value ?? "") as string | number,
          label: label == null ? String(value ?? "") : String(label),
        };
      }),
    );
    pending.catch(() => optionCache.delete(key));
    optionCache.set(key, pending);
  }
  return pending;
}

function useRelationLabels(resource: CrudResource) {
  const [labels, setLabels] = useState<Record<string, Map<string, string>>>({});

  useEffect(() => {
    let cancelled = false;
    const entries = resource.columns.filter(
      (column) => column.editor?.type === "asyncSelect" && !column.hideInTable,
    );
    void Promise.all(
      entries.map(async (column) => {
        const options = await loadRelationOptions(column.editor!).catch(() => []);
        return [column.key, new Map(options.map((option) => [String(option.value), option.label ?? String(option.value)]))] as const;
      }),
    ).then((pairs) => {
      if (!cancelled) setLabels(Object.fromEntries(pairs));
    });
    return () => {
      cancelled = true;
    };
  }, [resource]);

  return labels;
}

function useAppFeedback() {
  const { message, modal } = App.useApp();
  return { message, modal };
}

function renderCell(
  column: ColumnDef,
  row: Row,
  t: (key: string, vars?: Record<string, string | number>) => string,
  relations: Map<string, string> | undefined,
): ReactNode {
  const value = column.display ? column.display(row) : row[column.key];
  if (value == null || value === "") return <span className="fa-muted">-</span>;

  switch (column.format) {
    case "status": {
      const option = editorOptions(column.editor).find((item) => String(item.value) === String(value));
      const label = option
        ? editorLabel(option, t)
        : value === "active"
          ? t("common.enabled")
          : value === "disabled" || value === "inactive"
            ? t("common.disabled")
            : String(value);
      const color =
        value === "dir"
          ? "geekblue"
          : value === "menu"
            ? "blue"
            : value === "active"
              ? "green"
              : value === "button"
                ? "purple"
                : value === "disabled" || value === "inactive" || value === "lost"
                  ? "red"
                  : "default";
      return <Tag color={color}>{label}</Tag>;
    }
    case "boolean":
      return value ? <Tag color="green">{t("common.yes")}</Tag> : <Tag>{t("common.no")}</Tag>;
    case "password":
      return "••••••••";
    case "number":
      return formatNumber(Number(value));
    case "datetime":
      return formatDateTime(value as string | number);
    case "unix":
      return value ? formatDateTime(Number(value)) : "-";
    case "bytes":
      return formatBytes(Number(value));
    case "json":
      return <code className="fa-code">{JSON.stringify(value)}</code>;
    case "tags":
    case "array": {
      const list = Array.isArray(value) ? value : [value];
      return (
        <Space size={4} wrap>
          {list.map((item) => {
            const id = String(item);
            return (
              <Tag key={id} bordered={false}>
                {relations?.get(id) ?? id}
              </Tag>
            );
          })}
        </Space>
      );
    }
    default:
      if (relations && !Array.isArray(value)) {
        const label = relations.get(String(value));
        if (label) return label;
      }
      return Array.isArray(value) ? value.join(", ") : String(value);
  }
}

function buildTree(rows: Row[], idField: string, parentField: string): Row[] {
  const byId = new Map<string, Row>();
  for (const row of rows) byId.set(String(row[idField]), { ...row });
  const roots: Row[] = [];
  for (const row of byId.values()) {
    const parentId = row[parentField] == null ? null : String(row[parentField]);
    const parent = parentId ? byId.get(parentId) : undefined;
    if (parent && parent !== row) {
      const children = (parent.children as Row[] | undefined) ?? [];
      children.push(row);
      parent.children = children;
    } else {
      roots.push(row);
    }
  }
  const sortRows = (list: Row[]) => {
    list.sort((a, b) => Number(a.sort ?? 0) - Number(b.sort ?? 0));
    for (const row of list) if (row.children) sortRows(row.children as Row[]);
  };
  sortRows(roots);
  return roots;
}

type FieldBinding = {
  value?: unknown;
  checked?: boolean;
  onChange?: (value: unknown) => void;
};

function AsyncSelectField({
  editor,
  value,
  onChange,
}: { editor: FieldEditor } & FieldBinding) {
  const { t } = useTranslation();
  const [options, setOptions] = useState<SelectOption[]>([]);
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    void loadRelationOptions(editor)
      .then((next) => {
        if (!cancelled) setOptions(next);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [editor]);

  return (
    <Select
      value={value as string | string[] | undefined}
      onChange={onChange}
      showSearch
      loading={loading}
      optionFilterProp="label"
      allowClear={editor.allowClear ?? true}
      mode={editor.multiple ? "multiple" : undefined}
      options={options}
      placeholder={t("common.select")}
    />
  );
}

function buildPermissionTree(
  codes: string[],
  t: (key: string, vars?: Record<string, string | number>) => string,
): TreeDataNode[] {
  const groups = new Map<
    string,
    { title: string; children: Array<{ code: string; title: ReactNode }> }
  >();
  for (const code of codes) {
    const parts = permissionParts(code, t);
    const group = groups.get(parts.prefix) ?? { title: parts.group, children: [] };
    group.children.push({
      code,
      title: (
        <span className="fa-perm-label">
          <span>{parts.label}</span>
          <code>{code}</code>
        </span>
      ),
    });
    groups.set(parts.prefix, group);
  }
  return [...groups.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([prefix, group]) => ({
      key: `g:${prefix}`,
      title: group.title,
      children: group.children
        .slice()
        .sort((a, b) => a.code.localeCompare(b.code))
        .map((leaf) => ({
          key: leaf.code,
          title: leaf.title,
        })),
    }));
}

function PermissionCodesField(props: { value?: string[]; onChange?: (value: string[]) => void }) {
  const { t } = useTranslation();
  const tr = t as unknown as (key: string, vars?: Record<string, string | number>) => string;
  const [codes, setCodes] = useState<string[]>([]);
  const [keyword, setKeyword] = useState("");

  useEffect(() => {
    void client
      .get<{ data: string[] }>("/admin/permission-codes")
      .then((body) => setCodes(body.data ?? []))
      .catch(() => setCodes([]));
  }, []);

  const filtered = useMemo(() => {
    const needle = keyword.trim().toLowerCase();
    if (!needle) return codes;
    return codes.filter((code) => {
      const parts = permissionParts(code, tr);
      return (
        code.toLowerCase().includes(needle) ||
        parts.group.toLowerCase().includes(needle) ||
        parts.label.toLowerCase().includes(needle)
      );
    });
  }, [codes, keyword, tr]);

  const treeData = useMemo(() => buildPermissionTree(filtered, tr), [filtered, tr]);
  const leafSet = useMemo(() => new Set(codes), [codes]);
  const filteredLeafSet = useMemo(() => new Set(filtered), [filtered]);
  const checked = (props.value ?? []).filter((code) => leafSet.has(code));
  const selectedKinds = checked.map((code) => permissionParts(code, tr).kind);
  const visibleCheckedCount = checked.filter((code) => filteredLeafSet.has(code)).length;

  const selectVisible = () => {
    const next = new Set(checked);
    for (const code of filtered) next.add(code);
    props.onChange?.([...next]);
  };

  const clearVisible = () => {
    props.onChange?.(checked.filter((code) => !filteredLeafSet.has(code)));
  };

  return (
    <div className="fa-perm-tree">
      <div className="fa-perm-tree-toolbar">
        <Input.Search
          allowClear
          value={keyword}
          onChange={(event) => setKeyword(event.target.value)}
          placeholder={t("roles.permissionHint")}
        />
        <Space size={4} wrap>
          <Button size="small" type="link" onClick={selectVisible} disabled={!filtered.length}>
            {t("roles.permissionSelectVisible")}
          </Button>
          <Button
            size="small"
            type="link"
            onClick={clearVisible}
            disabled={!visibleCheckedCount}
          >
            {t("roles.permissionClearVisible")}
          </Button>
          <Button
            size="small"
            type="link"
            danger
            onClick={() => props.onChange?.([])}
            disabled={!checked.length}
          >
            {t("roles.permissionClearAll")}
          </Button>
        </Space>
      </div>
      <div className="fa-tree-box fa-perm-tree-box">
        <Tree
          checkable
          selectable={false}
          defaultExpandAll
          treeData={treeData}
          checkedKeys={checked}
          onCheck={(keys) => {
            const next = (Array.isArray(keys) ? keys : keys.checked)
              .map(String)
              .filter((key) => leafSet.has(key));
            props.onChange?.(next);
          }}
        />
      </div>
      <div className="fa-perm-tree-meta">
        <span>{t("roles.permissionSelected", { count: checked.length })}</span>
        {selectedKinds.includes("scope") ? (
          <Tag bordered={false}>
            {t("permissions.scopeCount", {
              count: selectedKinds.filter((kind) => kind === "scope").length,
            })}
          </Tag>
        ) : null}
        {selectedKinds.includes("field") ? (
          <Tag bordered={false}>
            {t("permissions.fieldCount", {
              count: selectedKinds.filter((kind) => kind === "field").length,
            })}
          </Tag>
        ) : null}
      </div>
    </div>
  );
}

function PermissionCodeField(props: { value?: string; onChange?: (value?: string) => void }) {
  const { t } = useTranslation();
  const tr = t as unknown as (key: string, vars?: Record<string, string | number>) => string;
  const [codes, setCodes] = useState<string[]>([]);

  useEffect(() => {
    void client
      .get<{ data: string[] }>("/admin/permission-codes")
      .then((body) => setCodes(body.data ?? []))
      .catch(() => setCodes([]));
  }, []);

  const options = useMemo(
    () =>
      codes.map((code) => {
        const parts = permissionParts(code, tr);
        return {
          value: code,
          label: `${parts.group} · ${parts.label}`,
        };
      }),
    [codes, tr],
  );

  return (
    <Select
      allowClear
      showSearch
      optionFilterProp="label"
      value={props.value}
      onChange={(next) => props.onChange?.(next)}
      options={options}
      placeholder={t("common.select")}
    />
  );
}

type MenuRow = {
  id: string;
  parent_id?: string | null;
  title: string;
  title_i18n?: Record<string, string> | null;
  menu_type?: string;
  sort?: number;
};

function buildMenuTree(rows: MenuRow[], lang: string): TreeDataNode[] {
  const byId = new Map<string, TreeDataNode & { parent_id?: string | null; sort?: number }>();
  for (const row of rows) {
    byId.set(row.id, {
      key: row.id,
      title: row.title_i18n?.[lang] ?? row.title_i18n?.["zh-CN"] ?? row.title,
      parent_id: row.parent_id ?? null,
      sort: row.sort ?? 0,
      children: [],
    });
  }
  const roots: TreeDataNode[] = [];
  for (const node of byId.values()) {
    const parent = node.parent_id ? byId.get(node.parent_id) : undefined;
    if (parent && parent !== node) (parent.children as TreeDataNode[]).push(node);
    else roots.push(node);
  }
  return roots;
}

function MenuTreeField(props: { value?: string[]; onChange?: (value: string[]) => void }) {
  const { i18n } = useTranslation();
  const [rows, setRows] = useState<MenuRow[]>([]);

  useEffect(() => {
    void client
      .get<{ data: MenuRow[] }>("/admin/menus?_limit=200")
      .then((body) => setRows(body.data ?? []))
      .catch(() => setRows([]));
  }, []);

  const treeData = useMemo(() => buildMenuTree(rows, i18n.language), [rows, i18n.language]);

  return (
    <div className="fa-tree-box">
      <Tree
        checkable
        defaultExpandAll
        selectable={false}
        treeData={treeData}
        checkedKeys={props.value ?? []}
        onCheck={(checked) =>
          props.onChange?.((Array.isArray(checked) ? checked : checked.checked).map(String))
        }
      />
    </div>
  );
}

function EditorField({ column, value, checked, onChange }: { column: ColumnDef } & FieldBinding) {
  const { t } = useTranslation();
  const tr = t as unknown as (key: string, vars?: Record<string, string | number>) => string;
  const editor = column.editor ?? { type: "text" as const };
  switch (editor.type) {
    case "password":
      return (
        <Input.Password
          value={value as string | undefined}
          onChange={(event) => onChange?.(event.target.value)}
          placeholder={t("users.passwordRule")}
          autoComplete="new-password"
        />
      );
    case "textarea":
      return (
        <Input.TextArea
          value={value as string | undefined}
          onChange={(event) => onChange?.(event.target.value)}
          rows={editor.rows ?? 3}
        />
      );
    case "number":
      return (
        <InputNumber
          value={value as number | undefined}
          onChange={onChange}
          min={editor.min}
          precision={editor.precision}
          style={{ width: "100%" }}
        />
      );
    case "switch":
      return <Switch checked={checked} onChange={onChange} />;
    case "select":
      return (
        <Select
          value={value as string | string[] | undefined}
          onChange={onChange}
          allowClear={editor.allowClear ?? true}
          mode={editor.multiple ? "multiple" : undefined}
          options={editorOptions(editor).map((option) => ({
            value: option.value,
            label: editorLabel(option, tr),
          }))}
        />
      );
    case "asyncSelect":
      return <AsyncSelectField editor={editor} value={value} onChange={onChange} />;
    case "tags":
      return (
        <Select
          value={value as string[] | undefined}
          onChange={onChange}
          mode="tags"
          allowClear
          options={editorOptions(editor).map((option) => ({
            value: option.value,
            label: option.label ?? String(option.value),
          }))}
        />
      );
    case "permissionCodes":
      return (
        <PermissionCodesField
          value={value as string[] | undefined}
          onChange={(next) => onChange?.(next)}
        />
      );
    case "permissionCode":
      return (
        <PermissionCodeField
          value={value as string | undefined}
          onChange={(next) => onChange?.(next)}
        />
      );
    case "menuTree":
      return (
        <MenuTreeField
          value={value as string[] | undefined}
          onChange={(next) => onChange?.(next)}
        />
      );
    case "componentKey":
      return (
        <Select
          showSearch
          allowClear
          value={value as string | undefined}
          onChange={onChange}
          optionFilterProp="label"
          placeholder={t("menus.componentKeyHint")}
          options={[...shellManifest.componentKeys].sort().map((key) => ({
            value: key,
            label: key,
          }))}
        />
      );
    default:
      return (
        <Input
          value={value as string | undefined}
          onChange={(event) => onChange?.(event.target.value)}
          allowClear
        />
      );
  }
}

export type CrudPageProps = {
  resource: CrudResource;
  tree?: boolean;
  parentField?: string;
  description?: string;
  extraActions?: (row: Row, helpers: { openEdit: (row: Row) => void; reload: () => void }) => ReactNode;
  hideSearch?: boolean;
  /** Always merged into list query filters (e.g. dict type_code). */
  fixedFilters?: Record<string, string | number | boolean>;
  /** Prefill create drawer values (merged after resource.initialValues). */
  createDefaults?: Row;
  /** Hide the ProTable header title (useful inside master-detail shells). */
  hideTitle?: boolean;
  /** Overlay width; defaults to the standard width of the chosen variant. */
  formWidth?: number;
};

type CrudPageImplProps = CrudPageProps & {
  /** Explicit create/edit surface; the page chooses the variant, nothing is inferred at runtime. */
  formSurface: "modal" | "drawer";
};

function CrudPage({
  resource,
  tree = false,
  parentField = "parent_id",
  description,
  extraActions,
  hideSearch = false,
  fixedFilters,
  createDefaults,
  hideTitle = true,
  formSurface,
  formWidth,
}: CrudPageImplProps) {
  const { t, i18n } = useTranslation();
  const tr = useMemo(
    () => t as unknown as (key: string, vars?: Record<string, string | number>) => string,
    [t],
  );
  const { message, modal } = useAppFeedback();
  const { data: identity } = useGetIdentity<{ id?: string; permissions?: string[] }>();
  const { compact } = useCompactLayout();
  const searchFormRef = useRef<ProFormInstance>();
  const importInputRef = useRef<HTMLInputElement>(null);
  const [form] = Form.useForm();
  const [filterForm] = Form.useForm();
  const [filterOpen, setFilterOpen] = useState(false);
  const [drawer, setDrawer] = useState<{ open: boolean; mode: Mode; row?: Row; extra?: Row }>({
    open: false,
    mode: "create",
  });
  const [saving, setSaving] = useState(false);
  const [selected, setSelected] = useState<string[]>([]);
  const defaultListQuery = tree
    ? "?tree=1"
    : buildListQueryString({
        start: 0,
        limit: resource.pageSize,
        q: undefined,
        filters: { ...(fixedFilters ?? {}) },
      });
  const listSeed = readListSurfaceSeed<Row>(listCacheKey(resource.listPath, defaultListQuery));
  const list = useListSurface<Row>({
    initialPageSize: resource.pageSize,
    seed: listSeed,
  });
  const {
    rows: listRows,
    total: listTotal,
    page: listPage,
    setPage: setListPage,
    fetching: listFetching,
    ready: listReady,
    pending: listPending,
    error: listError,
    setError: setListError,
    hydrate: hydrateList,
    begin: beginList,
    beginSilent: beginListSilent,
    commit: commitList,
    fail: failList,
  } = list;
  const [recycle, setRecycle] = useState<{ open: boolean; loading: boolean; rows: Row[] }>({
    open: false,
    loading: false,
    rows: [],
  });
  const [passwordRow, setPasswordRow] = useState<Row | null>(null);
  const [passwordForm] = Form.useForm();
  const [details, setDetails] = useState<DetailState>({
    open: false,
    loading: false,
    row: null,
    audit: [],
    related: [],
  });
  const lastQuery = useRef<{
    q?: string;
    filters?: Record<string, string | number | boolean>;
  }>({});
  const sortRef = useRef<{ key?: string; order?: "ascend" | "descend" }>({});

  const resourceName = useMemo(
    () => resource.listPath.replace(/^\/admin\//, "").split(/[/?]/)[0] ?? resource.listPath,
    [resource.listPath],
  );
  // System resources are not AdminRuntime resources, so `resource/action`
  // checks 404. Evaluate the explicit permission codes instead.
  const permissionPrefix = resourcePermissionPrefix(resourceName);
  const permissions = identity?.permissions ?? [];
  const hasPermissionCode = (action: string) => hasPermission(permissions, permissionPrefix, action);
  const allowCreate = hasPermissionCode("create");
  const allowEdit = hasPermissionCode("update");
  const allowDelete = hasPermissionCode("delete");
  const canReadAudit = permissions.includes("*") || permissions.includes("audit.read");

  const columns = useMemo(() => tableColumns(resource), [resource]);
  const searchColumns = useMemo(() => filterableColumns(resource), [resource]);
  const viewColumns = useMemo(
    () => columns.map((column) => ({ key: column.key, label: columnLabel(column, tr) })),
    [columns, tr],
  );
  const listViews = useListViews(resource.schemaId, viewColumns);
  const visibleColumns = useMemo(() => {
    const visible = new Set(listViews.visible);
    return columns.filter((column) => visible.has(column.key));
  }, [columns, listViews.visible]);
  const relations = useRelationLabels(resource);

  const bustListCache = useCallback(() => {
    invalidateResourceCache(resource.listPath);
  }, [resource.listPath]);

  const fetchList = useCallback(
    async (overrides?: {
      current?: number;
      pageSize?: number;
      silent?: boolean;
      formValues?: Record<string, unknown>;
    }) => {
      const current = overrides?.current ?? listPage.current;
      const pageSize = overrides?.pageSize ?? listPage.pageSize;
      const silent = overrides?.silent ?? false;

      const formValues =
        overrides?.formValues ??
        (compact
          ? (filterForm.getFieldsValue(true) as Record<string, unknown>)
          : ((searchFormRef.current?.getFieldsValue?.() as Record<string, unknown> | undefined) ??
            {}));
      const q = formValues.q ? String(formValues.q) : undefined;
      const filters = {
        ...listFilterValues(searchColumns, formValues),
        ...(fixedFilters ?? {}),
      };
      const queryFilters = {
        ...listRequestFilters(searchColumns, filters),
        ...(fixedFilters ?? {}),
      };
      lastQuery.current = { q, filters: queryFilters };
      listViews.setFilters(filters);

      const runTreeNetwork = async () => {
        const body = await client.get<{ data: Row[] }>(`${resource.listPath}?_limit=200`);
        let rows = body.data ?? [];
        if (q) {
          const needle = q.toLowerCase();
          rows = rows.filter((row) =>
            columns.some((column) =>
              String(row[column.key] ?? "").toLowerCase().includes(needle),
            ),
          );
        } else {
          rows = buildTree(rows, resource.idField, parentField);
        }
        return filterTreeRows(rows, filters);
      };

      if (tree) {
        const treeKey = listCacheKey(resource.listPath, "?tree=1");
        const canUseTreeCache = !q && Object.keys(filters).length === 0;
        if (!silent && canUseTreeCache && hydrateList(treeKey)) {
          const revalidateSeq = beginListSilent();
          void runTreeNetwork()
            .then((rows) =>
              commitList(revalidateSeq, { rows, total: rows.length }, treeKey),
            )
            .catch(() => undefined);
          return;
        }
        const seq = silent ? beginListSilent() : beginList();
        try {
          const rows = await runTreeNetwork();
          commitList(
            seq,
            { rows, total: rows.length },
            canUseTreeCache ? treeKey : undefined,
          );
        } catch (error) {
          const text = (error as Error).message || t("errors.generic");
          failList(seq, text, !silent);
          if (!silent) message.error(text);
        }
        return;
      }

      const sorter = sortRef.current;
      const queryText = buildListQueryString({
        start: (current - 1) * pageSize,
        limit: pageSize,
        q,
        filters: queryFilters,
        sort: sorter.key,
        order: sorter.order === "descend" ? "desc" : "asc",
      });
      const cacheKey = listCacheKey(resource.listPath, queryText);
      if (!silent && hydrateList(cacheKey)) {
        const revalidateSeq = beginListSilent();
        void client
          .get<{ data: Row[]; total: number }>(`${resource.listPath}${queryText}`)
          .then((body) => {
            commitList(
              revalidateSeq,
              { rows: body.data ?? [], total: body.total ?? 0 },
              cacheKey,
            );
          })
          .catch(() => undefined);
        return;
      }

      const seq = silent ? beginListSilent() : beginList();
      try {
        const body = await client.get<{ data: Row[]; total: number }>(
          `${resource.listPath}${queryText}`,
        );
        commitList(seq, { rows: body.data ?? [], total: body.total ?? 0 }, cacheKey);
      } catch (error) {
        const text = (error as Error).message || t("errors.generic");
        failList(seq, text, !silent);
        if (!silent) message.error(text);
      }
    },
    [
      beginList,
      beginListSilent,
      columns,
      commitList,
      compact,
      failList,
      filterForm,
      fixedFilters,
      hydrateList,
      listPage.current,
      listPage.pageSize,
      listViews,
      message,
      parentField,
      resource.idField,
      resource.listPath,
      searchColumns,
      t,
      tree,
    ],
  );

  const reload = useCallback(() => {
    bustListCache();
    void fetchList({ silent: false });
  }, [bustListCache, fetchList]);

  useEffect(() => {
    void fetchList({ silent: Boolean(listSeed) });
    // Cold/warm mount for this resource only — query identity changes go through UI handlers.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [resource.listPath, tree, resource.pageSize]);

  const openDetails = useCallback(
    async (row: Row) => {
      const id = String(row[resource.idField]);
      setDetails({ open: true, loading: true, row, audit: [], related: [] });
      try {
        const [audit, related] = await Promise.all([
          canReadAudit
            ? adminApi.audit({
                resource_id: resource.schemaId,
                record_id: id,
                limit: 20,
              })
            : Promise.resolve({ data: [] as AuditRow[] }),
          Promise.all(
            resource.relations
              .filter((relation) => relation.readable !== false)
              .map(async (relation) => {
                const target = crudResources[relation.target_resource];
                if (!target) return null;
                try {
                  const body = await adminApi.listResource(target, {
                    limit: 5,
                    filters: { [relation.remote_key]: id },
                  });
                  return {
                    name: relation.name,
                    label: t(`relationLabels.${relation.name}`, {
                      defaultValue: relation.name.replaceAll("_", " "),
                    }),
                    rows: (body.data ?? []) as Row[],
                    total: body.total ?? 0,
                    columns: relationColumns(target),
                    idField: target.idField,
                  };
                } catch {
                  return null;
                }
              }),
          ),
        ]);
        setDetails({
          open: true,
          loading: false,
          row,
          audit: audit.data ?? [],
          related: related.filter((group): group is NonNullable<typeof group> => Boolean(group)),
        });
      } catch (error) {
        message.error((error as Error).message);
        setDetails((previous) => ({ ...previous, loading: false }));
      }
    },
    [canReadAudit, message, resource.idField, resource.relations, resource.schemaId, t],
  );

  const openCreate = useCallback(
    (extra?: Row) => {
      setDrawer({
        open: true,
        mode: "create",
        extra: { ...(createDefaults ?? {}), ...(extra ?? {}) },
      });
    },
    [createDefaults],
  );

  const openEdit = useCallback((row: Row) => {
    setDrawer({ open: true, mode: "edit", row });
  }, []);

  useEffect(() => {
    if (!drawer.open) return;
    if (drawer.mode === "edit" && drawer.row) {
      const prepared = resource.prepareInitial ? resource.prepareInitial({ ...drawer.row }) : { ...drawer.row };
      form.setFieldsValue(prepared);
    } else {
      form.resetFields();
      form.setFieldsValue({ ...(resource.initialValues ?? {}), ...(drawer.extra ?? {}) });
    }
  }, [drawer, form, resource]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const tag = target?.tagName?.toLowerCase();
      const typing =
        tag === "input" ||
        tag === "textarea" ||
        tag === "select" ||
        target?.isContentEditable;
      if (event.key === "Escape" && drawer.open) {
        setDrawer((prev) => ({ ...prev, open: false }));
        return;
      }
      if (typing) return;
      if (event.key.toLowerCase() === "n" && allowCreate && !drawer.open) {
        event.preventDefault();
        openCreate();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [allowCreate, drawer.open, openCreate]);

  const tableColumnsDef: ProColumns<Row>[] = useMemo(() => {
    const defs: ProColumns<Row>[] = [];
    if (!hideSearch) {
      defs.push({ title: t("common.search"), dataIndex: "q", hideInTable: true });
    }
    for (const column of visibleColumns) {
      const searchable = searchColumns.some((candidate) => candidate.key === column.key);
      const options = editorOptions(column.editor);
      defs.push({
        title: columnLabel(column, tr),
        dataIndex: column.key,
        onCell: () =>
          ({ "data-label": columnLabel(column, tr) }) as TdHTMLAttributes<HTMLTableCellElement>,
        width: column.width,
        ellipsis: true,
        hideInSearch: !searchable,
        valueType:
          searchable && (column.editor?.type === "select" || column.editor?.type === "switch" || column.format === "boolean")
            ? "select"
            : searchable && column.editor?.type === "number"
              ? "digit"
              : undefined,
        valueEnum:
          searchable && options.length
            ? Object.fromEntries(
                options.map((option) => [
                  String(option.value),
                  { text: editorLabel(option, tr) },
                ]),
              )
            : column.format === "boolean"
              ? { true: { text: t("common.yes") }, false: { text: t("common.no") } }
              : undefined,
        sorter: !tree,
        render: (_: unknown, row: Row) => renderCell(column, row, tr, relations[column.key]),
      });
    }
    defs.push({
      title: t("common.operations"),
      valueType: "option",
      onCell: () =>
        ({ "data-label": t("common.operations") }) as TdHTMLAttributes<HTMLTableCellElement>,
      width: tree ? 250 : 290,
      hideInSetting: true,
      hideInSearch: true,
      render: (_: unknown, row: Row) => (
        <Space size={4} wrap>
          <Button
            type="link"
            size="small"
            icon={<EyeOutlined />}
            onClick={() => void openDetails(row)}
          >
            {t("common.details")}
          </Button>
          {tree ? (
            <Button
              type="link"
              size="small"
              icon={<PlusOutlined />}
              onClick={() => openCreate({ [parentField]: row[resource.idField] })}
            >
              {t("menus.addChild")}
            </Button>
          ) : null}
          {allowEdit ? (
            <Button type="link" size="small" icon={<EditOutlined />} onClick={() => openEdit(row)}>
              {t("common.edit")}
            </Button>
          ) : null}
          {resource.resetPasswordPath && allowEdit ? (
            <Button
              type="link"
              size="small"
              icon={<KeyOutlined />}
              onClick={() => {
                passwordForm.resetFields();
                setPasswordRow(row);
              }}
            >
              {t("users.resetPassword")}
            </Button>
          ) : null}
          {extraActions?.(row, { openEdit, reload })}
          {allowDelete ? (
            <Button
              type="link"
              size="small"
              danger
              icon={<DeleteOutlined />}
              onClick={() =>
                modal.confirm({
                  title: t("common.confirmDelete"),
                  okText: t("common.delete"),
                  okButtonProps: { danger: true },
                  onOk: async () => {
                    try {
                      await client.del(
                        `${resource.writePath}/${encodeURIComponent(String(row[resource.idField]))}`,
                      );
                      message.success(t("common.deleted"));
                      reload();
                    } catch (error) {
                      message.error((error as Error).message);
                    }
                  },
                })
              }
            >
              {t("common.delete")}
            </Button>
          ) : null}
        </Space>
      ),
    });
    return defs;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    visibleColumns,
    relations,
    tree,
    parentField,
    searchColumns,
    allowEdit,
    allowDelete,
    extraActions,
    openCreate,
    openDetails,
    openEdit,
    reload,
    resource,
    t,
  ]);

  const submit = async () => {
    const values = (await form.validateFields()) as Row;
    const mode = drawer.mode;
    const row = drawer.row;
    if (resource.capabilities.versionField && row) {
      values[resource.capabilities.versionField] = row[resource.capabilities.versionField];
    }
    const payload = resource.toBody ? resource.toBody(values, { mode, row }) : values;
    const key = newIdempotencyKey();
    setSaving(true);
    try {
      if (mode === "edit" && row) {
        await client.put(
          `${resource.writePath}/${encodeURIComponent(String(row[resource.idField]))}`,
          payload,
          { idempotencyKey: key },
        );
      } else {
        await client.post(resource.writePath, payload, { idempotencyKey: key });
      }
      message.success(t("common.saved"));
      clearRelationCache();
      setDrawer((prev) => ({ ...prev, open: false }));
      reload();
    } catch (error) {
      const mapped = mapCrudWriteError(error, { resourceKey: resource.key, t });
      message.error(mapped.message);
      if (mapped.isOptimisticLock) reload();
    } finally {
      setSaving(false);
    }
  };

  const exportXlsx = useCallback(async () => {
    try {
      const blob = await client.blob(
        `${resource.writePath}/export.xlsx${buildListQueryString(lastQuery.current)}`,
      );
      downloadBlob(blob, `${resource.key}.xlsx`);
    } catch (error) {
      message.error((error as Error).message);
    }
  }, [message, resource.key, resource.writePath]);

  const importXlsx = useCallback(async (file: File) => {
    try {
      const content_base64 = await fileToBase64(file);
      const result = await client.post<{ created: number; failed: Array<{ row: number; error: string }> }>(
        `${resource.writePath}/import`,
        { content_base64 },
      );
      if (result.failed.length) {
        message.warning(
          t("common.importPartial", {
            created: result.created,
            failed: result.failed.length,
            row: result.failed[0].row,
            error: result.failed[0].error,
          }),
        );
      } else {
        message.success(t("common.imported", { created: result.created }));
      }
      reload();
    } catch (error) {
      message.error((error as Error).message);
    }
    return false;
  }, [message, reload, resource.writePath, t]);

  const runBatchDelete = useCallback(() => {
    if (!selected.length) return;
    modal.confirm({
      title: t("common.batchDeleteConfirm", { count: selected.length }),
      okText: t("common.delete"),
      okButtonProps: { danger: true },
      onOk: async () => {
        try {
          const result = await client.post<{ deleted: number; failed: Array<{ id: string; error: string }> }>(
            `${resource.writePath}/batch-delete`,
            { ids: selected },
          );
          if (result.failed.length) {
            message.warning(
              t("common.batchDeletePartial", {
                deleted: result.deleted,
                failed: result.failed.length,
              }),
            );
          } else {
            message.success(t("common.batchDeleted", { count: result.deleted }));
          }
          setSelected([]);
          reload();
        } catch (error) {
          message.error((error as Error).message);
        }
      },
    });
  }, [message, modal, reload, resource.writePath, selected, t]);

  const loadRecycle = useCallback(async () => {
    setRecycle((prev) => ({ ...prev, loading: true }));
    try {
      const body = await client.get<{ data: Row[] }>(`${resource.writePath}/recycle`);
      setRecycle({ open: true, loading: false, rows: body.data ?? [] });
    } catch (error) {
      message.error((error as Error).message);
      setRecycle((prev) => ({ ...prev, loading: false }));
    }
  }, [message, resource.writePath]);

  const columnsState = useMemo(
    () => ({
      value: Object.fromEntries(
        columns.map((column) => [column.key, { show: listViews.visible.includes(column.key) }]),
      ),
      onChange: (state: Record<string, { show?: boolean }>) => {
        const next = columns
          .filter((column) => state[column.key]?.show !== false)
          .map((column) => column.key);
        listViews.setVisible(next.length ? next : columns.map((column) => column.key));
      },
    }),
    [columns, listViews],
  );


  const overflowActions = useMemo(
    () =>
      buildCrudOverflowActions({
        allowCreate,
        allowDelete,
        excel: Boolean(resource.capabilities.excel),
        softDelete: Boolean(resource.capabilities.softDelete),
        selectedCount: selected.length,
        labels: {
          create: t("common.create"),
          exportXlsx: t("common.exportXlsx"),
          importXlsx: t("common.importXlsx"),
          recycle: t("common.recycle"),
          batchDelete: t("common.batchDelete", { count: selected.length }),
        },
        onCreate: () => openCreate(),
        onExport: () => void exportXlsx(),
        onImportClick: () => importInputRef.current?.click(),
        onRecycle: () => void loadRecycle(),
        onBatchDelete: runBatchDelete,
      }),
    [
      allowCreate,
      allowDelete,
      exportXlsx,
      loadRecycle,
      openCreate,
      resource.capabilities.excel,
      resource.capabilities.softDelete,
      runBatchDelete,
      selected.length,
      t,
    ],
  );

  const [activeFilterCount, setActiveFilterCount] = useState(0);
  const recountFilters = useCallback(() => {
    const values = filterForm.getFieldsValue(true) as Record<string, unknown>;
    setActiveFilterCount(
      Object.entries(values).filter(([, value]) => value !== undefined && value !== null && value !== "").length,
    );
  }, [filterForm]);

  const fieldsForCard = useCallback(
    (row: Row): ResourceCardField[] => {
      const fields: ResourceCardField[] = visibleColumns.map((column, index) => {
        const key = column.key;
        const role =
          index === 0
            ? "title"
            : key === "status" || key === "enabled" || column.format === "boolean"
              ? "meta"
              : "field";
        return {
          key,
          label: columnLabel(column, tr),
          value: renderCell(column, row, tr, relations[column.key]),
          role,
        };
      });
      return fields;
    },
    [relations, tr, visibleColumns],
  );

  const rowActions = useCallback(
    (row: Row): ReactNode => {
      const option = tableColumnsDef.find((column) => column.valueType === "option");
      const rendered = option?.render?.({} as never, row, 0, {} as never, {} as never);
      return (rendered as ReactNode) ?? null;
    },
    [tableColumnsDef],
  );

  const emptyState = listError ? (
    <AdminState
      tone="error"
      title={t("common.loadFailed")}
      description={listError}
      action={
        <Button
          type="primary"
          onClick={() => {
            setListError(null);
            reload();
          }}
        >
          {t("common.retry")}
        </Button>
      }
    />
  ) : (
    <AdminState title={t("states.noRecordsTitle")} description={t("states.noRecordsBody")} />
  );

  const compactList = (
    <div className="fa-crud-compact">
      <div className="fa-crud-compact-toolbar">
        {!hideSearch ? (
          <FilterSurface
            compact
            activeCount={activeFilterCount}
            open={filterOpen}
            onOpenChange={setFilterOpen}
            filtersLabel={t("common.filters")}
            applyLabel={t("common.searchAction")}
            resetLabel={t("common.reset")}
            onApply={() => {
              const values = filterForm.getFieldsValue(true) as Record<string, unknown>;
              searchFormRef.current?.setFieldsValue(values);
              recountFilters();
              setListPage((prev) => ({ ...prev, current: 1 }));
              void fetchList({ current: 1 });
            }}
            onReset={() => {
              filterForm.resetFields();
              searchFormRef.current?.resetFields();
              recountFilters();
              setListPage((prev) => ({ ...prev, current: 1 }));
              void fetchList({ current: 1 });
            }}
          >
            <Form form={filterForm} layout="vertical">
              <Form.Item name="q" label={t("common.search")}>
                <Input allowClear placeholder={t("common.searchPlaceholder")} />
              </Form.Item>
              {searchColumns.map((column) => {
                const options = editorOptions(column.editor);
                if (options.length || column.format === "boolean") {
                  return (
                    <Form.Item key={column.key} name={column.key} label={columnLabel(column, tr)}>
                      <Select
                        allowClear
                        options={
                          options.length
                            ? options.map((option) => ({
                                value: option.value,
                                label: editorLabel(option, tr),
                              }))
                            : [
                                { value: "true", label: t("common.yes") },
                                { value: "false", label: t("common.no") },
                              ]
                        }
                      />
                    </Form.Item>
                  );
                }
                return (
                  <Form.Item key={column.key} name={column.key} label={columnLabel(column, tr)}>
                    <Input allowClear />
                  </Form.Item>
                );
              })}
            </Form>
          </FilterSurface>
        ) : null}
        <ListViewBar
          api={listViews}
          onApply={(filters) => {
            filterForm.setFieldsValue({ q: undefined, ...filters });
            searchFormRef.current?.setFieldsValue({ q: undefined, ...filters });
            void fetchList({ current: 1 });
          }}
          onReset={() => {
            filterForm.resetFields();
            searchFormRef.current?.resetFields();
            void fetchList({ current: 1 });
          }}
        />
        <ActionOverflow compact actions={overflowActions} moreLabel={t("common.more")} />
      </div>
      <ResourceListBody
        rowKey={(row) => String(row[resource.idField])}
        rows={listRows}
        loading={listFetching || !listReady}
        pendingRows={listPage.pageSize}
        empty={emptyState}
        fieldsForRow={fieldsForCard}
        actionsForRow={rowActions}
        selectable={Boolean(resource.capabilities.batchDelete && allowDelete)}
        selectedKeys={selected}
        onSelectChange={setSelected}
        batchBar={
          <Space wrap>
            <span>{t("common.selected", { count: selected.length })}</span>
            <Button danger onClick={runBatchDelete}>
              {t("common.batchDelete", { count: selected.length })}
            </Button>
          </Space>
        }
      />
      {tree ? null : (
        <Pagination
          className="fa-crud-compact-pagination"
          style={{ marginTop: 16, textAlign: "center" }}
          current={listPage.current}
          pageSize={listPage.pageSize}
          total={listTotal}
          showSizeChanger
          showTotal={(total) => t("common.total", { total })}
          onChange={(current, pageSize) => {
            setListPage({ current, pageSize });
            void fetchList({ current, pageSize });
          }}
        />
      )}
    </div>
  );

  const table = (
      <>
      <input
        ref={importInputRef}
        type="file"
        accept=".xlsx"
        hidden
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = "";
          if (file) void importXlsx(file);
        }}
      />
      <ProTable<Row>
        className={`fa-protable fa-responsive-table${tree ? " fa-table-scroll-x" : ""}`}
        rowKey={(row) => String(row[resource.idField])}
        formRef={searchFormRef}
        columns={tableColumnsDef}
        columnsState={columnsState}
        scroll={
          tree
            ? { x: "max-content" }
            : { y: listSurfaceBodyScrollY(listPage.pageSize) }
        }
        dataSource={listRows}
        loading={tableLoading(listFetching || !listReady, listRows.length > 0)}
        style={listSurfaceSlotStyle(listPage.pageSize)}
        pagination={
          compact || tree
            ? false
            : {
                current: listPage.current,
                pageSize: listPage.pageSize,
                total: listTotal,
                showSizeChanger: true,
                showTotal: (total) => t("common.total", { total }),
              }
        }
        rowSelection={
          compact
            ? undefined
            : resource.capabilities.batchDelete
              ? {
                  selectedRowKeys: selected,
                  onChange: (keys) => setSelected(keys.map(String)),
                }
              : undefined
        }
        search={compact || hideSearch ? false : { labelWidth: "auto", defaultCollapsed: true }}
        onSubmit={(values) => {
          setListPage((prev) => ({ ...prev, current: 1 }));
          void fetchList({
            current: 1,
            formValues: values as Record<string, unknown>,
          });
        }}
        onReset={() => {
          setListPage((prev) => ({ ...prev, current: 1 }));
          void fetchList({ current: 1, formValues: {} });
        }}
        onChange={(pagination, _filters, sorter) => {
          if (compact || tree) return;
          const next = Array.isArray(sorter) ? sorter[0] : sorter;
          const key = next && "field" in next ? String(next.field ?? "") : undefined;
          const order =
            next && "order" in next
              ? (next.order as "ascend" | "descend" | undefined)
              : undefined;
          const sortChanged =
            sortRef.current.key !== (key || undefined) || sortRef.current.order !== order;
          if (sortChanged) {
            sortRef.current = { key: key || undefined, order };
          }

          const current = Number(pagination.current ?? listPage.current);
          const pageSize = Number(pagination.pageSize ?? listPage.pageSize);
          const pageChanged =
            current !== listPage.current || pageSize !== listPage.pageSize;
          if (pageChanged) {
            setListPage({ current, pageSize });
          }
          if (!sortChanged && !pageChanged) return;
          void fetchList({
            current,
            pageSize,
            silent: listRows.length > 0 && !pageChanged,
          });
        }}
        options={
          compact
            ? false
            : defaultProTableOptions({
                // Controlled `dataSource` lists have no ProTable `request`, so the
                // default reload no-ops. Use the page reload helper (cache bust + fetch).
                reload: () => {
                  reload();
                },
              })
        }
        /* LEFT: data ops (create/import/export/recycle). RIGHT: views + option icons. */
        toolbar={
          compact || (!overflowActions.length && !(hideTitle && description))
            ? undefined
            : {
                title: (
                  <div className="fa-protable-toolbar-start">
                    {hideTitle && description ? (
                      <span className="fa-table-subtitle">{description}</span>
                    ) : null}
                    {overflowActions.length ? (
                      <ActionOverflow
                        compact={false}
                        actions={overflowActions}
                        moreLabel={t("common.more")}
                      />
                    ) : null}
                  </div>
                ),
              }
        }
        toolBarRender={
          compact
            ? false
            : () => [
                <ListViewBar
                  key="views"
                  api={listViews}
                  onApply={(filters) => {
                    searchFormRef.current?.setFieldsValue({ q: undefined, ...filters });
                    setListPage((prev) => ({ ...prev, current: 1 }));
                    void fetchList({ current: 1 });
                  }}
                  onReset={() => {
                    searchFormRef.current?.resetFields();
                    setListPage((prev) => ({ ...prev, current: 1 }));
                    void fetchList({ current: 1, formValues: {} });
                  }}
                />,
              ]
        }
        tableViewRender={(_, defaultDom) => (compact ? compactList : defaultDom)}
        locale={{
          emptyText: listSurfaceEmptyText({
            pending: listPending,
            rows: listPage.pageSize,
            content: emptyState,
          }),
        }}
        cardBordered
      />
      </>
  );

  const formWidthResolved =
    formWidth ?? (formSurface === "modal" ? DIALOG_WIDTHS.formModal : DIALOG_WIDTHS.formDrawer);
  const formTitle = `${drawer.mode === "edit" ? t("common.edit") : t("common.create")} · ${t(resource.titleKey)}`;
  const closeForm = () => setDrawer((previous) => ({ ...previous, open: false }));
  const formBody = (
    <Form form={form} layout="vertical" requiredMark="optional">
      <div className="fa-form-grid">
        {formColumns(resource, drawer.mode).map((column) => (
          <Form.Item
            key={column.key}
            name={column.key}
            label={columnLabel(column, tr)}
            extra={
              column.key === "allowed_entries"
                ? t("users.entriesHelp")
                : column.key === "password"
                  ? t("users.passwordRule")
                  : column.key === "component_key"
                    ? t("menus.componentKeyHint")
                    : column.key === "permissions" && resource.key === "system.roles"
                      ? t("roles.permissionHint")
                      : undefined
            }
            rules={column.required ? [{ required: true }] : undefined}
            valuePropName={column.editor?.type === "switch" ? "checked" : "value"}
            className={isWideFormEditor(column) ? "fa-form-span" : undefined}
          >
            <EditorField column={column} />
          </Form.Item>
        ))}
      </div>
    </Form>
  );

  return (
    <>
      {hideTitle ? (
        table
      ) : (
        <AdminPage title={t(resource.titleKey)} subtitle={description}>
          {table}
        </AdminPage>
      )}
      {compact || formSurface === "drawer" ? (
        <OverlayShell
          compact={compact}
          kind="form"
          title={formTitle}
          open={drawer.open}
          onClose={closeForm}
          width={formWidthResolved}
          forceRender
          footer={
            <>
              <Button onClick={closeForm}>{t("common.cancel")}</Button>
              <Button type="primary" loading={saving} onClick={() => void submit()}>
                {t("common.save")}
              </Button>
            </>
          }
        >
          {formBody}
        </OverlayShell>
      ) : (
        <Modal
          title={formTitle}
          width={formWidthResolved}
          open={drawer.open}
          forceRender
          okText={t("common.save")}
          cancelText={t("common.cancel")}
          confirmLoading={saving}
          onOk={() => void submit()}
          onCancel={closeForm}
        >
          {formBody}
        </Modal>
      )}

      <OverlayShell
        compact={compact}
        kind="sheet"
        title={t("common.recycle")}
        open={recycle.open}
        onClose={() => setRecycle((prev) => ({ ...prev, open: false }))}
        width={DIALOG_WIDTHS.tableDrawer}
      >
        <Table<Row>
          rowKey={(row) => String(row[resource.idField])}
          size="small"
          loading={recycle.loading}
          dataSource={recycle.rows}
          pagination={false}
          locale={{
            emptyText: (
              <AdminState
                title={t("common.recycleEmpty")}
                description={t("common.recycleEmptyBody")}
              />
            ),
          }}
        >
          {columns.slice(0, 4).map((column) => (
            <Table.Column
              key={column.key}
              dataIndex={column.key}
              title={columnLabel(column, tr)}
              render={(_: unknown, row: Row) => renderCell(column, row, tr, relations[column.key])}
            />
          ))}
          <Table.Column
            title={t("common.operations")}
            width={200}
            render={(_: unknown, row: Row) => (
              <Space>
                <Button
                  size="small"
                  onClick={() =>
                    void client
                      .post(`${resource.writePath}/recycle/${encodeURIComponent(String(row[resource.idField]))}/restore`)
                      .then(() => {
                        message.success(t("common.restored"));
                        void loadRecycle();
                        reload();
                      })
                      .catch((error: Error) => message.error(error.message))
                  }
                >
                  {t("common.restore")}
                </Button>
                <Button
                  size="small"
                  danger
                  onClick={() =>
                    modal.confirm({
                      title: t("common.purgeConfirm"),
                      okText: t("common.purge"),
                      okButtonProps: { danger: true },
                      onOk: () =>
                        client
                          .del(`${resource.writePath}/recycle/${encodeURIComponent(String(row[resource.idField]))}`)
                          .then(() => {
                            message.success(t("common.purged"));
                            void loadRecycle();
                          })
                          .catch((error: Error) => message.error(error.message)),
                    })
                  }
                >
                  {t("common.purge")}
                </Button>
              </Space>
            )}
          />
        </Table>
      </OverlayShell>

      <OverlayShell
        compact={compact}
        kind="detail"
        title={`${t("common.details")} · ${t(resource.titleKey)}`}
        width={DIALOG_WIDTHS.detailDrawer}
        open={details.open}
        onClose={() => setDetails((previous) => ({ ...previous, open: false }))}
        footer={
          allowEdit && details.row ? (
            <Button
              type="primary"
              icon={<EditOutlined />}
              onClick={() => {
                setDetails((previous) => ({ ...previous, open: false }));
                openEdit(details.row!);
              }}
            >
              {t("common.edit")}
            </Button>
          ) : undefined
        }
      >
        {details.loading ? <Typography.Text type="secondary">{t("common.loading")}</Typography.Text> : null}
        {details.row ? (
          <Space direction="vertical" size={24} style={{ width: "100%" }}>
            <Descriptions bordered column={1} size="small">
              {columns
                .filter((column) => column.format !== "password")
                .map((column) => (
                  <Descriptions.Item key={column.key} label={columnLabel(column, tr)}>
                    {renderCell(column, details.row!, tr, relations[column.key])}
                  </Descriptions.Item>
                ))}
            </Descriptions>
            {details.related.map((group) => (
              <section key={group.name}>
                <Typography.Title level={5}>
                  {group.label} · {group.total}
                </Typography.Title>
                <Table<Row>
                  size="small"
                  rowKey={(relatedRow) => String(relatedRow[group.idField])}
                  dataSource={group.rows}
                  pagination={false}
                  columns={group.columns.map((column) => ({
                    title: columnLabel(column, tr),
                    dataIndex: column.key,
                    render: (_value: unknown, relatedRow: Row) =>
                      renderCell(column, relatedRow, tr, undefined),
                  }))}
                  locale={{
                    emptyText: (
                      <AdminState
                        title={t("common.noData")}
                        description={t("common.noDataBody")}
                      />
                    ),
                  }}
                />
              </section>
            ))}
            {canReadAudit ? (
              <section>
                <Typography.Title level={5}>{t("audit.recordHistory")}</Typography.Title>
                {details.audit.length ? (
                  <Timeline
                    items={details.audit.map((entry) => ({
                      children: (
                        <Space direction="vertical" size={2}>
                          <span>
                            <Tag color="processing">{entry.action}</Tag>
                            {formatDateTime(
                              entry.at,
                              i18n.language as "zh-CN" | "en-US",
                            )}
                          </span>
                          <Typography.Text type="secondary">
                            {entry.actor_user_id ?? "-"}
                          </Typography.Text>
                        </Space>
                      ),
                    }))}
                  />
                ) : (
                  <AdminState
                    title={t("audit.recordHistoryEmpty")}
                    description={t("audit.recordHistoryEmptyBody")}
                  />
                )}
              </section>
            ) : null}
          </Space>
        ) : null}
      </OverlayShell>

      <Modal
        title={t("users.resetTitle", { name: String(passwordRow?.username ?? passwordRow?.[resource.idField] ?? "") })}
        width={DIALOG_WIDTHS.smallModal}
        open={Boolean(passwordRow)}
        onCancel={() => setPasswordRow(null)}
        okText={t("users.resetPassword")}
        onOk={async () => {
          const values = await passwordForm.validateFields();
          if (!passwordRow) return;
          try {
            await client.post(
              `${resource.resetPasswordPath!(String(passwordRow[resource.idField]))}`,
              { password: values.password },
            );
            message.success(t("users.resetDone"));
            setPasswordRow(null);
          } catch (error) {
            message.error((error as Error).message);
          }
        }}
      >
        <p className="fa-muted">{t("users.resetHint")}</p>
        <Form form={passwordForm} layout="vertical">
          <Form.Item
            name="password"
            label={t("auth.newPassword")}
            rules={[
              { required: true, message: t("auth.passwordRequired") },
              { min: 8, message: t("users.passwordRule") },
            ]}
          >
            <Input.Password autoComplete="new-password" />
          </Form.Item>
        </Form>
      </Modal>

    </>
  );
}

export function CrudModalPage(props: CrudPageProps) {
  return <CrudPage {...props} formSurface="modal" />;
}

export function CrudDrawerPage(props: CrudPageProps) {
  return <CrudPage {...props} formSurface="drawer" />;
}
