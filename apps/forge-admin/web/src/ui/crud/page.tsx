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
import { useIdentity } from "@/core/auth/identity";
import { useTenantUiPolicy } from "@/core/auth/tenant-mode";
import { CRUD_PAGE_SIZE_OPTIONS, labeledColumnTitle } from "@/core/crud/table";
import { newIdempotencyKey } from "@/core/http/idempotency";
import { downloadBlob, fileToBase64 } from "@/core/platform/browser";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { defaultProTableOptions, mapCrudWriteError } from "@/core/platform/table-ux";
import { type AuditRow } from "@/core/platform/types";
import { buildListQueryString } from "@/core/query/filters";
import { listFilterValues, listRequestFilters } from "@/core/query/list-filters";
import { columnLabel, crudResources, editorLabel, filterableColumns, hasPermission, resourcePermissionPrefix, tableColumns, type ColumnDef, type CrudResource } from "@/core/resources/resource-registry";
import {
  App,
  Button,
  Form,
  Input,
  Modal,
  Pagination,
  Select,
  Space,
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
import { useTranslator } from "@/core/platform/i18n/use-translator";
import { adminApi, client } from "@/runtime/forge-client";
import { useListViews } from "@/runtime/list-views";
import { ListViewBar } from "@/ui/list-views-bar";
import { AdminPage } from "@/ui/AdminPage";
import { AdminState } from "@/ui/AdminState";
import {
  ActionOverflow,
  FilterSurface,
  ResourceListBody,
  useCompactLayout,
  type ResourceCardField,
} from "@/ui/compact";
import { useQueryClient } from "@tanstack/react-query";
import {
  type ResourceListInput,
  type ResourceSort,
} from "@/core/query/resource-keys";
import { ListSurfacePending } from "@/ui/list-surface";
import { tableLoading } from "@/runtime/table-loading";
import { CrudDetailDrawer } from "@/ui/crud/detail";
import {
  CrudFormDrawer,
  CrudFormFields,
  CrudRecycleDrawer,
} from "@/ui/crud/drawer";
import { EditorField, editorOptions } from "@/core/crud/fields";
import { renderCrudCell } from "@/core/crud/render-cell";
import { buildCrudToolbarActions } from "@/core/crud/toolbar";
import { useCrudList } from "@/core/crud/use-crud-list";
import { useRelationLabels } from "@/core/crud/use-relation-labels";

type Row = Record<string, unknown>;
type Mode = "create" | "edit";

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


function useAppFeedback() {
  const { message, modal } = App.useApp();
  return { message, modal };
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


export type CrudPageProps = {
  resource: CrudResource;
  tree?: boolean;
  parentField?: string;
  description?: string;
  extraActions?: (row: Row, helpers: { openEdit: (row: Row) => void; reload: () => void }) => ReactNode;
  /** Extra toolbar controls rendered beside the primary actions. */
  toolbarExtra?: ReactNode;
  hideSearch?: boolean;
  /** Always merged into list query filters (e.g. dict type_code). */
  fixedFilters?: Record<string, string | number | boolean>;
  /** Prefill create drawer values (merged after resource.initialValues). */
  createDefaults?: Row;
  /** Hide the ProTable header title (useful inside master-detail shells). */
  hideTitle?: boolean;
  /** Overlay width; defaults to the standard width of the chosen variant. */
  formWidth?: number;
  /** Server-owned rows (e.g. builtin roles) render a read-only form. */
  isRowReadOnly?: (row: Row) => boolean;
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
  toolbarExtra,
  hideSearch = false,
  fixedFilters,
  createDefaults,
  hideTitle = true,
  formSurface,
  formWidth,
  isRowReadOnly,
}: CrudPageImplProps) {
  const queryClient = useQueryClient();
  const { t, i18n } = useTranslation();
  const tr = useTranslator();
  const { message, modal } = useAppFeedback();
  const { data: identity } = useIdentity();
  const { compact } = useCompactLayout();
  const searchFormRef = useRef<ProFormInstance | undefined>(undefined);
  const importInputRef = useRef<HTMLInputElement>(null);
  const [form] = Form.useForm();
  const [filterForm] = Form.useForm();
  const [filterOpen, setFilterOpen] = useState(false);
  const [drawer, setDrawer] = useState<{ open: boolean; mode: Mode; row?: Row; extra?: Row }>({
    open: false,
    mode: "create",
  });
  const [saving, setSaving] = useState(false);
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
  const resourceName = useMemo(
    () => resource.listPath.replace(/^\/admin\//, "").split(/[/?]/)[0] ?? resource.listPath,
    [resource.listPath],
  );
  // System resources are not AdminRuntime resources, so `resource/action`
  // checks 404. Evaluate the explicit permission codes instead.
  const permissionPrefix = resourcePermissionPrefix(resourceName);
  const permissions = identity?.permissions ?? [];
  const hasPermissionCode = (action: string) => hasPermission(permissions, permissionPrefix, action);
  const templateManage =
    resourceName === "templates" &&
    hasPermission(permissions, "messaging.template", "manage");
  const allowCreate = templateManage || hasPermissionCode("create");
  const allowEdit = templateManage || hasPermissionCode("update");
  const allowDelete = templateManage || hasPermissionCode("delete");
  const canReadAudit = permissions.includes("*") || permissions.includes("audit.read");

  // Tenant is a server stamp: show the column/filter/form only to platform
  // admins in `multi` (single mode and tenant users hide it entirely).
  const tenantUi = useTenantUiPolicy();
  const hideTenantField = useCallback(
    (column: ColumnDef) => column.key !== "tenant_id" || tenantUi.showTenantControls,
    [tenantUi.showTenantControls],
  );
  const columns = useMemo(
    () => tableColumns(resource).filter(hideTenantField),
    [resource, hideTenantField],
  );
  const searchColumns = useMemo(
    () => filterableColumns(resource).filter(hideTenantField),
    [resource, hideTenantField],
  );
  const viewColumns = useMemo(
    () => columns.map((column) => ({ key: column.key, label: columnLabel(column, tr) })),
    [columns, tr],
  );
  const listViews = useListViews(resource.schemaId, viewColumns);
  const visibleColumns = useMemo(() => {
    const visible = new Set(listViews.visible);
    return columns.filter((column) => visible.has(column.key));
  }, [columns, listViews.visible]);

  const loadList = useCallback(
    async (input: ResourceListInput) => {
      if (tree) {
        const body = await client.get<{ data: Row[] }>(`${resource.listPath}?pagination[page]=1&pagination[pageSize]=200`);
        let rows = body.data ?? [];
        if (input.q) {
          const needle = input.q.toLowerCase();
          rows = rows.filter((row) =>
            columns.some((column) =>
              String(row[column.key] ?? "").toLowerCase().includes(needle),
            ),
          );
        } else {
          rows = buildTree(rows, resource.idField, parentField);
        }
        rows = filterTreeRows(rows, input.filters ?? {});
        return { rows, total: rows.length };
      }

      const queryText = buildListQueryString({
        page: input.page,
        pageSize: input.pageSize,
        q: input.q,
        filters: input.filters,
        sorters: input.sort
          ? [{ field: input.sort.field, order: input.sort.direction }]
          : undefined,
      });
      const fixedQuery = Object.entries(fixedFilters ?? {})
        .map(
          ([key, value]) =>
            `${encodeURIComponent(key)}=${encodeURIComponent(String(value))}`,
        )
        .join("&");
      const listQuery = fixedQuery
        ? `${queryText}${queryText ? "&" : "?"}${fixedQuery}`
        : queryText;
      const body = await client.get<{ data: Row[]; total: number }>(
        `${resource.listPath}${listQuery}`,
      );
      return { rows: body.data ?? [], total: body.total ?? 0 };
    },
    [columns, parentField, resource.idField, resource.listPath, tree, fixedFilters],
  );
  const list = useCrudList<Row>(
    resource,
    {
      page: 1,
      pageSize: resource.pageSize,
      filters: { ...(fixedFilters ?? {}) },
      tree,
    },
    loadList,
  );
  const {
    selection: selected,
    setSelection: setSelected,
    page: listCurrentPage,
    pageSize: listPageSize,
    rows: listRows,
    total: listTotal,
    fetching: listFetching,
    initialLoading: listPending,
    error: listError,
    q: listQ,
    filters: listFilters,
    sort: listSort,
    applyQuery,
    setPage,
    setPageSize,
    setSort,
    invalidate,
    refetch,
  } = list;
  const relations = useRelationLabels(resource, listRows);
  const listPage = { current: listCurrentPage, pageSize: listPageSize };
  const listReady = !listPending;
  const listSetFilters = listViews.setFilters;

  /** Search / saved-view commits only — never used for pagination or sort clicks. */
  const applySearch = useCallback(
    (formValues?: Record<string, unknown>) => {
      const values =
        formValues ??
        (compact
          ? (filterForm.getFieldsValue(true) as Record<string, unknown>)
          : ((searchFormRef.current?.getFieldsValue?.() as Record<string, unknown> | undefined) ??
            {}));
      const q = values.q ? String(values.q) : undefined;
      const filters = {
        ...listFilterValues(searchColumns, values),
        ...(fixedFilters ?? {}),
      };
      const queryFilters = {
        ...listRequestFilters(searchColumns, filters),
        ...(fixedFilters ?? {}),
      };
      listSetFilters(filters);
      applyQuery({ q, filters: queryFilters });
    },
    [applyQuery, compact, filterForm, fixedFilters, listSetFilters, searchColumns],
  );

  const setListPage = useCallback(
    (next: { current: number; pageSize: number }) => {
      if (next.pageSize !== listPageSize) {
        setPageSize(next.pageSize);
        return;
      }
      setPage(next.current);
    },
    [listPageSize, setPage, setPageSize],
  );

  const setListSort = useCallback(
    (next: ResourceSort | undefined) => {
      setSort(next);
      setPage(1);
    },
    [setPage, setSort],
  );

  const reload = useCallback(() => {
    invalidate();
  }, [invalidate]);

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
                page: 1,
                pageSize: 20,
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
                    page: 1,
                    pageSize: 5,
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

  const cellRenderByKey = useMemo(() => {
    const map = new Map<string, (_: unknown, row: Row) => ReactNode>();
    for (const column of visibleColumns) {
      map.set(column.key, (_: unknown, row: Row) =>
        renderCrudCell(column, row, tr, relations[column.key]),
      );
    }
    return map;
  }, [relations, tr, visibleColumns]);

  const tableColumnsDef: ProColumns<Row>[] = useMemo(() => {
    const defs: ProColumns<Row>[] = [];
    if (!hideSearch) {
      defs.push({ title: t("common.search"), dataIndex: "q", hideInTable: true });
    }
    for (const column of visibleColumns) {
      const searchable = searchColumns.some((candidate) => candidate.key === column.key);
      const options = editorOptions(column.editor);
      const { title, onCell } = labeledColumnTitle(column, tr);
      defs.push({
        title,
        dataIndex: column.key,
        onCell,
        width: column.width,
        ellipsis: true,
        search: searchable,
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
        // Controlled sort: AntD must not own sorter state or it will fight
        // `useCrudList` and re-emit table onChange on data commits.
        sortOrder:
          !tree && listSort?.field === column.key
            ? listSort.direction === "desc"
              ? "descend"
              : "ascend"
            : null,
        render: cellRenderByKey.get(column.key),
      });
    }
    const operationsTitle = t("common.operations");
    const operationsCellProps = {
      "data-label": operationsTitle,
    } as TdHTMLAttributes<HTMLTableCellElement>;
    defs.push({
      title: operationsTitle,
      valueType: "option",
      onCell: () => operationsCellProps,
      width: tree ? 250 : 290,
      hideInSetting: true,
      search: false,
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
          {tree && !(isRowReadOnly?.(row) ?? false) ? (
            <Button
              type="link"
              size="small"
              icon={<PlusOutlined />}
              onClick={() => openCreate({ [parentField]: row[resource.idField] })}
            >
              {t("menus.addChild")}
            </Button>
          ) : null}
          {allowEdit && !(isRowReadOnly?.(row) ?? false) ? (
            <Button type="link" size="small" icon={<EditOutlined />} onClick={() => openEdit(row)}>
              {t("common.edit")}
            </Button>
          ) : null}
          {resource.resetPasswordPath && allowEdit && !(isRowReadOnly?.(row) ?? false) ? (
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
          {allowDelete && !(isRowReadOnly?.(row) ?? false) ? (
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
  }, [
    allowDelete,
    allowEdit,
    cellRenderByKey,
    extraActions,
    hideSearch,
    isRowReadOnly,
    listSort,
    message,
    modal,
    openCreate,
    openDetails,
    openEdit,
    parentField,
    passwordForm,
    reload,
    resource,
    searchColumns,
    setPasswordRow,
    t,
    tr,
    tree,
    visibleColumns,
  ]);

  const submit = async () => {
    // A server-owned row is read-only: never validate/submit it (a disabled
    // required field would reject and surface as an unhandled rejection).
    if (isRowReadOnly?.(drawer.row ?? {}) ?? false) return;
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
      void queryClient.removeQueries({
        queryKey: ["admin", "relation-options"],
      });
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
        `${resource.writePath}/export.xlsx${buildListQueryString({
          q: listQ,
          filters: listFilters,
          sorters: listSort
            ? [{ field: listSort.field, order: listSort.direction }]
            : undefined,
        })}`,
      );
      downloadBlob(blob, `${resource.key}.xlsx`);
    } catch (error) {
      message.error((error as Error).message);
    }
  }, [
    listFilters,
    listQ,
    listSort,
    message,
    resource.key,
    resource.writePath,
  ]);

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
  }, [message, modal, reload, resource.writePath, selected, setSelected, t]);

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

  // Column visibility is owned by ListViewBar + `visibleColumns` filtering.
  // Do not pass controlled `columnsState` into ProTable: ProComponents 3
  // echoes `columnsState.onChange` from `setColumnsMap` during sync, which
  // feeds setState → new value → sync → Maximum update depth.

  const overflowActions = useMemo(
    () =>
      buildCrudToolbarActions({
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
          value: renderCrudCell(column, row, tr, relations[column.key]),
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
            void refetch();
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
              applySearch(values);
            }}
            onReset={() => {
              filterForm.resetFields();
              searchFormRef.current?.resetFields();
              recountFilters();
              applySearch({});
            }}
          >
            <Form form={filterForm} layout="vertical" requiredMark="optional">
              <Form.Item name="q" label={t("common.search")}>
                <Input allowClear placeholder={t("common.searchPlaceholder")} />
              </Form.Item>
              {searchColumns.map((column) => {
                if (column.editor?.type === "asyncSelect") {
                  return (
                    <Form.Item key={column.key} name={column.key} label={columnLabel(column, tr)}>
                      <EditorField column={column} />
                    </Form.Item>
                  );
                }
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
            const values = { q: undefined, ...filters };
            filterForm.setFieldsValue(values);
            searchFormRef.current?.setFieldsValue(values);
            applySearch(values);
          }}
          onReset={() => {
            filterForm.resetFields();
            searchFormRef.current?.resetFields();
            applySearch({});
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
          pageSizeOptions={CRUD_PAGE_SIZE_OPTIONS}
          showTotal={(total) => t("common.total", { total })}
          onChange={(current, pageSize) => {
            setListPage({ current, pageSize });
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
        className="fa-protable fa-data-page fa-responsive-table"
        cardProps={{ className: "fa-data-card" }}
        rowKey={(row) => String(row[resource.idField])}
        formRef={searchFormRef}
        columns={tableColumnsDef}
        scroll={{ x: "max-content" }}
        dataSource={listRows}
        loading={tableLoading(
          listFetching || !listReady,
          listPending,
        )}
        pagination={
          compact || tree
            ? false
            : {
                current: listPage.current,
                pageSize: listPage.pageSize,
                total: listTotal,
                showSizeChanger: true,
                pageSizeOptions: CRUD_PAGE_SIZE_OPTIONS,
                showTotal: (total) => t("common.total", { total }),
                // Page ownership lives here — not on Table `onChange`, which
                // AntD/ProTable also fire when dataSource/total commits.
                onChange: (current, pageSize) => {
                  setListPage({ current, pageSize });
                },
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
          applySearch(values as Record<string, unknown>);
        }}
        onReset={() => {
          applySearch({});
        }}
        onChange={(_pagination, _filters, sorter, extra) => {
          // Sort only. Pagination uses `pagination.onChange`; search uses
          // onSubmit/onReset. Mixing them into one handler re-created filters
          // on every data commit and fed Maximum update depth.
          if (compact || tree || extra.action !== "sort") return;
          const next = Array.isArray(sorter) ? sorter[0] : sorter;
          const key = next && "field" in next ? String(next.field ?? "") : undefined;
          const order =
            next && "order" in next
              ? (next.order as "ascend" | "descend" | undefined)
              : undefined;
          setListSort(
            key && order
              ? {
                  field: key,
                  direction: order === "descend" ? "desc" : "asc",
                }
              : undefined,
          );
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
          compact || (!overflowActions.length && !(hideTitle && description) && !toolbarExtra)
            ? undefined
            : {
                title: (
                  <div className="fa-protable-toolbar-start">
                    {hideTitle && description ? (
                      <span className="fa-table-subtitle">{description}</span>
                    ) : null}
                    {toolbarExtra}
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
                    const values = { q: undefined, ...filters };
                    searchFormRef.current?.setFieldsValue(values);
                    applySearch(values);
                  }}
                  onReset={() => {
                    searchFormRef.current?.resetFields();
                    applySearch({});
                  }}
                />,
              ]
        }
        tableViewRender={(_, defaultDom) => {
          // ProComponents 3 passes a lazy factory (`getBaseTableDom`), not an element.
          if (compact) return compactList;
          return typeof defaultDom === "function" ? defaultDom() : defaultDom;
        }}
        locale={{
          emptyText: listPending ? <ListSurfacePending /> : emptyState,
        }}
        cardBordered
      />
      </>
  );

  const formWidthResolved =
    formWidth ?? (formSurface === "modal" ? DIALOG_WIDTHS.formModal : DIALOG_WIDTHS.formDrawer);
  const formTitle = `${drawer.mode === "edit" ? t("common.edit") : t("common.create")} · ${t(resource.titleKey)}`;
  const closeForm = () => setDrawer((previous) => ({ ...previous, open: false }));
  const readOnlyRow = isRowReadOnly?.(drawer.row ?? {}) ?? false;

  return (
    <>
      {hideTitle ? (
        table
      ) : (
        <AdminPage title={t(resource.titleKey)} subtitle={description}>
          {table}
        </AdminPage>
      )}
      <CrudFormDrawer
        compact={compact}
        formSurface={formSurface}
        open={drawer.open}
        title={formTitle}
        width={formWidthResolved}
        saving={saving}
        onClose={closeForm}
        onSubmit={() => void submit()}
        cancelLabel={t("common.cancel")}
        saveLabel={t("common.save")}
      >
        <CrudFormFields
          resource={resource}
          mode={drawer.mode}
          form={form}
          readOnly={readOnlyRow}
          t={tr}
        />
      </CrudFormDrawer>

      <CrudRecycleDrawer
        compact={compact}
        open={recycle.open}
        onClose={() => setRecycle((prev) => ({ ...prev, open: false }))}
        title={t("common.recycle")}
        loading={recycle.loading}
        rows={recycle.rows}
        columns={columns}
        idField={resource.idField}
        relations={relations}
        t={tr}
        emptyTitle={t("common.recycleEmpty")}
        emptyBody={t("common.recycleEmptyBody")}
        operationsLabel={t("common.operations")}
        restoreLabel={t("common.restore")}
        purgeLabel={t("common.purge")}
        onRestore={(row) =>
          void client
            .post(`${resource.writePath}/recycle/${encodeURIComponent(String(row[resource.idField]))}/restore`)
            .then(() => {
              message.success(t("common.restored"));
              void loadRecycle();
              reload();
            })
            .catch((error: Error) => message.error(error.message))
        }
        onPurge={(row) =>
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
      />

      <CrudDetailDrawer
        compact={compact}
        open={details.open}
        onClose={() => setDetails((previous) => ({ ...previous, open: false }))}
        title={`${t("common.details")} · ${t(resource.titleKey)}`}
        loading={details.loading}
        loadingLabel={t("common.loading")}
        row={details.row}
        columns={columns}
        relations={relations}
        related={details.related}
        audit={details.audit}
        canReadAudit={canReadAudit}
        allowEdit={allowEdit}
        onEdit={(row) => {
          setDetails((previous) => ({ ...previous, open: false }));
          openEdit(row);
        }}
        t={tr}
        locale={i18n.language as "zh-CN" | "en-US"}
        editLabel={t("common.edit")}
        auditTitle={t("audit.recordHistory")}
        auditEmptyTitle={t("audit.recordHistoryEmpty")}
        auditEmptyBody={t("audit.recordHistoryEmptyBody")}
        noDataTitle={t("common.noData")}
        noDataBody={t("common.noDataBody")}
      />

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
        <Form form={passwordForm} layout="vertical" requiredMark="optional">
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
