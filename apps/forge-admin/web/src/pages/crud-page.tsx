import {
  DeleteOutlined,
  DownloadOutlined,
  EditOutlined,
  KeyOutlined,
  PlusOutlined,
  RestOutlined,
  UploadOutlined,
} from "@ant-design/icons";
import {
  ProTable,
  type ActionType,
  type ProColumns,
} from "@ant-design/pro-components";
import {
  buildListQueryString,
  columnLabel,
  downloadBlob,
  editorLabel,
  fileToBase64,
  filterableColumns,
  formatBytes,
  formatDateTime,
  formatNumber,
  formColumns,
  hasPermission,
  listFilterValues,
  listRequestFilters,
  newIdempotencyKey,
  resourcePermissionPrefix,
  tableColumns,
  type ColumnDef,
  type CrudResource,
  type FieldEditor,
  type SelectOption,
} from "@/admin";
import { useGetIdentity } from "@refinedev/core";
import {
  App,
  Button,
  Drawer,
  Form,
  Input,
  InputNumber,
  Modal,
  Select,
  Space,
  Switch,
  Table,
  Tag,
  Tree,
  Upload,
  type TreeDataNode,
} from "antd";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type { ProFormInstance } from "@ant-design/pro-components";
import { useTranslation } from "react-i18next";
import { client } from "../forge-client";
import { useListViews } from "../list-views";
import { ListViewBar } from "../list-views-bar";

type Row = Record<string, unknown>;
type Mode = "create" | "edit";

const optionCache = new Map<string, Promise<SelectOption[]>>();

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

function useContextMenu() {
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
      const label = option ? editorLabel(option, t) : String(value);
      const color =
        value === "active" || value === "menu" || value === "dir"
          ? value === "dir"
            ? "geekblue"
            : value === "menu"
              ? "blue"
              : "green"
          : value === "button"
            ? "purple"
            : "red";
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

function PermissionCodesField(props: { value?: string[]; onChange?: (value: string[]) => void }) {
  const { t } = useTranslation();
  const [codes, setCodes] = useState<string[]>([]);

  useEffect(() => {
    void client
      .get<{ data: string[] }>("/admin/permission-codes")
      .then((body) => setCodes(body.data ?? []))
      .catch(() => setCodes([]));
  }, []);

  return (
    <Select
      mode="multiple"
      allowClear
      showSearch
      optionFilterProp="label"
      placeholder={t("roles.permissionHint")}
      value={props.value ?? []}
      onChange={props.onChange}
      options={codes.map((code) => ({ label: code, value: code }))}
      maxTagCount="responsive"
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
    case "menuTree":
      return (
        <MenuTreeField
          value={value as string[] | undefined}
          onChange={(next) => onChange?.(next)}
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
};

export function CrudPage({
  resource,
  tree = false,
  parentField = "parent_id",
  description,
  extraActions,
  hideSearch = false,
}: CrudPageProps) {
  const { t } = useTranslation();
  const tr = useMemo(
    () => t as unknown as (key: string, vars?: Record<string, string | number>) => string,
    [t],
  );
  const { message, modal } = useContextMenu();
  const { data: identity } = useGetIdentity<{ id?: string; permissions?: string[] }>();
  const actionRef = useRef<ActionType>();
  const searchFormRef = useRef<ProFormInstance>();
  const [form] = Form.useForm();
  const [drawer, setDrawer] = useState<{ open: boolean; mode: Mode; row?: Row; extra?: Row }>({
    open: false,
    mode: "create",
  });
  const [saving, setSaving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [selected, setSelected] = useState<string[]>([]);
  const [recycle, setRecycle] = useState<{ open: boolean; loading: boolean; rows: Row[] }>({
    open: false,
    loading: false,
    rows: [],
  });
  const [passwordRow, setPasswordRow] = useState<Row | null>(null);
  const [passwordForm] = Form.useForm();
  const lastQuery = useRef<{
    q?: string;
    filters?: Record<string, string | number | boolean>;
  }>({});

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

  const columns = useMemo(() => tableColumns(resource), [resource]);
  const searchColumns = useMemo(() => filterableColumns(resource), [resource]);
  const viewColumns = useMemo(
    () => columns.map((column) => ({ key: column.key, label: columnLabel(column, tr) })),
    [columns, tr],
  );
  const listViews = useListViews(
    identity?.id ? `${identity.id}:${resource.listPath}` : resource.listPath,
    viewColumns,
  );
  const visibleColumns = useMemo(() => {
    const visible = new Set(listViews.visible);
    return columns.filter((column) => visible.has(column.key));
  }, [columns, listViews.visible]);
  const relations = useRelationLabels(resource);

  const reload = useCallback(() => actionRef.current?.reload(), []);

  const openCreate = useCallback(
    (extra?: Row) => {
      setDrawer({ open: true, mode: "create", extra });
    },
    [],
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
      width: tree ? 250 : 290,
      hideInSetting: true,
      hideInSearch: true,
      render: (_: unknown, row: Row) => (
        <Space size={4} wrap>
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
      const code = (error as { code?: string }).code;
      if (code === "conflict" && resource.key === "system.users") {
        message.error(t("users.usernameExists"));
      } else {
        message.error((error as Error).message);
      }
      if (code === "conflict") reload();
    } finally {
      setSaving(false);
    }
  };

  const exportXlsx = async () => {
    setBusy(true);
    try {
      const blob = await client.blob(
        `${resource.writePath}/export.xlsx${buildListQueryString(lastQuery.current)}`,
      );
      downloadBlob(blob, `${resource.key}.xlsx`);
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const importXlsx = async (file: File) => {
    setBusy(true);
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
    } finally {
      setBusy(false);
    }
    return false;
  };

  const runBatchDelete = () => {
    if (!selected.length) return;
    modal.confirm({
      title: t("common.batchDeleteConfirm", { count: selected.length }),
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
  };

  const loadRecycle = async () => {
    setRecycle((prev) => ({ ...prev, loading: true }));
    try {
      const body = await client.get<{ data: Row[] }>(`${resource.writePath}/recycle`);
      setRecycle({ open: true, loading: false, rows: body.data ?? [] });
    } catch (error) {
      message.error((error as Error).message);
      setRecycle((prev) => ({ ...prev, loading: false }));
    }
  };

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


  return (
    <>
      <ProTable<Row>
        className="fa-protable"
        headerTitle={
          <div className="fa-table-title">
            <span>{t(resource.titleKey)}</span>
            {description ? <span className="fa-table-subtitle">{description}</span> : null}
          </div>
        }
        rowKey={(row) => String(row[resource.idField])}
        actionRef={actionRef}
        formRef={searchFormRef}
        columns={tableColumnsDef}
        columnsState={columnsState}
        scroll={tree ? { x: "max-content" } : undefined}
        pagination={tree ? false : { pageSize: resource.pageSize, showSizeChanger: true, showTotal: (total) => t("common.total", { total }) }}
        rowSelection={
          resource.capabilities.batchDelete
            ? {
                selectedRowKeys: selected,
                onChange: (keys) => setSelected(keys.map(String)),
              }
            : undefined
        }
        search={hideSearch ? false : { labelWidth: "auto", defaultCollapsed: true }}
        options={{ density: false, reload: true, setting: false, fullScreen: false }}
        toolBarRender={() => [
          <ListViewBar
            key="views"
            api={listViews}
            onApply={(filters) => {
              searchFormRef.current?.setFieldsValue({ q: undefined, ...filters });
              actionRef.current?.reload();
            }}
            onReset={() => {
              searchFormRef.current?.resetFields();
              actionRef.current?.reload();
            }}
          />,
          resource.capabilities.excel ? (
            <Button key="export" icon={<DownloadOutlined />} loading={busy} onClick={() => void exportXlsx()}>
              {t("common.exportXlsx")}
            </Button>
          ) : null,
          resource.capabilities.excel && allowCreate ? (
            <Upload key="import" accept=".xlsx" showUploadList={false} disabled={busy} beforeUpload={(file) => importXlsx(file)}>
              <Button icon={<UploadOutlined />} disabled={busy}>
                {t("common.importXlsx")}
              </Button>
            </Upload>
          ) : null,
          resource.capabilities.softDelete && allowDelete ? (
            <Button key="recycle" icon={<RestOutlined />} onClick={() => void loadRecycle()}>
              {t("common.recycle")}
            </Button>
          ) : null,
          resource.capabilities.batchDelete && allowDelete && selected.length ? (
            <Button key="batch" danger onClick={runBatchDelete}>
              {t("common.batchDelete", { count: selected.length })}
            </Button>
          ) : null,
          allowCreate ? (
            <Button key="create" type="primary" icon={<PlusOutlined />} onClick={() => openCreate()}>
              {t("common.create")}
            </Button>
          ) : null,
        ]}
        request={async (params, sort) => {
          const q = params.q ? String(params.q) : undefined;
          const filters = listFilterValues(searchColumns, params);
          const queryFilters = listRequestFilters(searchColumns, filters);
          lastQuery.current = { q, filters: queryFilters };
          listViews.setFilters(filters);
          if (tree) {
            try {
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
              rows = filterTreeRows(rows, filters);
              return { data: rows, total: rows.length, success: true };
            } catch (error) {
              message.error((error as Error).message);
              return { data: [], total: 0, success: false };
            }
          }
          const current = Number(params.current ?? 1);
          const pageSize = Number(params.pageSize ?? resource.pageSize);
          const sorter = Object.entries(sort ?? {})[0];
          try {
            const body = await client.get<{ data: Row[]; total: number }>(
              `${resource.listPath}${buildListQueryString({
                start: (current - 1) * pageSize,
                limit: pageSize,
                q,
                filters: queryFilters,
                sort: sorter?.[0],
                order: sorter?.[1] === "descend" ? "desc" : "asc",
              })}`,
            );
            return { data: body.data ?? [], total: body.total ?? 0, success: true };
          } catch (error) {
            message.error((error as Error).message);
            return { data: [], total: 0, success: false };
          }
        }}
        cardBordered
      />

      <Drawer
        title={`${drawer.mode === "edit" ? t("common.edit") : t("common.create")} · ${t(resource.titleKey)}`}
        width={560}
        open={drawer.open}
        forceRender
        onClose={() => setDrawer((prev) => ({ ...prev, open: false }))}
        extra={
          <Space>
            <Button onClick={() => setDrawer((prev) => ({ ...prev, open: false }))}>{t("common.cancel")}</Button>
            <Button type="primary" loading={saving} onClick={() => void submit()}>
              {t("common.save")}
            </Button>
          </Space>
        }
      >
        <Form form={form} layout="vertical" requiredMark="optional">
          <div className="fa-form-grid">
            {formColumns(resource, drawer.mode).map((column) => (
              <Form.Item
                key={column.key}
                name={column.key}
                label={columnLabel(column, tr)}
                rules={column.required ? [{ required: true }] : undefined}
                valuePropName={column.editor?.type === "switch" ? "checked" : "value"}
                className={column.editor?.type === "menuTree" || column.editor?.type === "textarea" ? "fa-form-span" : undefined}
              >
                <EditorField column={column} />
              </Form.Item>
            ))}
          </div>
        </Form>
      </Drawer>

      <Drawer
        title={t("common.recycle")}
        width={720}
        open={recycle.open}
        onClose={() => setRecycle((prev) => ({ ...prev, open: false }))}
      >
        <Table<Row>
          rowKey={(row) => String(row[resource.idField])}
          size="small"
          loading={recycle.loading}
          dataSource={recycle.rows}
          pagination={false}
          locale={{ emptyText: t("common.recycleEmpty") }}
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
      </Drawer>

      <Modal
        title={t("users.resetTitle", { name: String(passwordRow?.username ?? passwordRow?.[resource.idField] ?? "") })}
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
