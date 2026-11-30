import { DownloadOutlined, RestOutlined, UploadOutlined } from "@ant-design/icons";
import {
  ModalForm,
  ProFormDigit,
  ProFormSelect,
  ProFormSwitch,
  ProFormText,
  ProTable,
  type ActionType,
  type ProColumns,
} from "@ant-design/pro-components";
import { useCan, useGetIdentity } from "@refinedev/core";
import { Button, Modal, Space, Table, Upload, message } from "antd";
import { useMemo, useRef, useState, type Key } from "react";
import { useTranslation } from "react-i18next";
import { api, apiBlob } from "../api";
import { useListViews } from "../list-views";
import { ListViewBar } from "../list-views-bar";

function resourceFromPath(path: string): string {
  const cleaned = path.replace(/^\//, "").replace(/^admin\//, "");
  return cleaned.split(/[/?]/)[0] || cleaned;
}

function fileToBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = String(reader.result ?? "");
      resolve(result.slice(result.indexOf(",") + 1));
    };
    reader.onerror = () => reject(reader.error ?? new Error("read failed"));
    reader.readAsDataURL(file);
  });
}

function downloadBlob(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.click();
  URL.revokeObjectURL(url);
}

export type SelectOption = { label: string; value: string | number };

export type ColumnEditor =
  | { type: "text" }
  | { type: "number" }
  | { type: "switch" }
  | {
      type: "select";
      options: SelectOption[];
      multiple?: boolean;
      allowClear?: boolean;
    }
  | {
      type: "asyncSelect";
      endpoint: string;
      labelField?: string;
      valueField?: string;
      multiple?: boolean;
      allowClear?: boolean;
    };

export type CrudColumn = {
  title: string;
  dataIndex: string;
  editable?: boolean;
  required?: boolean;
  editor?: ColumnEditor;
};

type Props = {
  title: string;
  listPath: string;
  writePath: string;
  columns: CrudColumn[];
  idField?: string;
  /** Include this field from the loaded row on update (optimistic lock). */
  versionField?: string;
  softDelete?: boolean;
  excel?: boolean;
  batchDelete?: boolean;
  toBody?: (row: Record<string, unknown>) => unknown;
  prepareInitial?: (row: Record<string, unknown>) => Record<string, unknown>;
};

type ListResponse = { data: Record<string, unknown>[]; total: number };
type ImportResult = { created: number; failed: Array<{ row: number; error: string }> };

async function loadOptions(
  endpoint: string,
  labelField?: string,
  valueField?: string,
): Promise<SelectOption[]> {
  const body = await api<{ data: unknown[] }>(`${endpoint}?_limit=200`);
  return (body.data ?? []).map((item) => {
    if (typeof item === "string") return { label: item, value: item };
    const obj = item as Record<string, unknown>;
    const value = valueField ? obj[valueField] : obj.id;
    const label = labelField ? obj[labelField] : value;
    return {
      label: label == null ? String(value) : String(label),
      value: value as string | number,
    };
  });
}

export function CrudTable({
  title,
  listPath,
  writePath,
  columns,
  idField = "id",
  versionField,
  softDelete = false,
  excel = false,
  batchDelete = false,
  toBody,
  prepareInitial,
}: Props) {
  const actionRef = useRef<ActionType>();
  const { t } = useTranslation();
  const { data: identity } = useGetIdentity<{ id?: string }>();
  const resource = resourceFromPath(listPath);
  const { data: canCreate } = useCan({ resource, action: "create" });
  const { data: canEdit } = useCan({ resource, action: "edit" });
  const { data: canDelete } = useCan({ resource, action: "delete" });
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<Record<string, unknown> | null>(null);
  const [busy, setBusy] = useState(false);
  const [selected, setSelected] = useState<string[]>([]);
  const [recycleOpen, setRecycleOpen] = useState(false);
  const [recycleLoading, setRecycleLoading] = useState(false);
  const [recycleRows, setRecycleRows] = useState<Record<string, unknown>[]>([]);

  const viewColumns = useMemo(
    () => columns.map((c) => ({ key: c.dataIndex, label: c.title })),
    [columns],
  );
  const listViews = useListViews(
    identity?.id ? `${identity.id}:${listPath}` : listPath,
    viewColumns,
  );
  const columnsState = useMemo(() => {
    const value: Record<string, { show: boolean }> = {};
    for (const column of viewColumns) {
      value[column.key] = { show: listViews.visible.includes(column.key) };
    }
    return { value, onChange: () => {} };
  }, [listViews.visible, viewColumns]);

  const onDelete = async (row: Record<string, unknown>) => {
    try {
      await api(`${writePath}/${row[idField]}`, { method: "DELETE" });
      message.success(t("common.deleted"));
      actionRef.current?.reload();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  const loadRecycle = async () => {
    setRecycleLoading(true);
    try {
      const body = await api<{ data: Record<string, unknown>[] }>(`${writePath}/recycle`);
      setRecycleRows(body.data ?? []);
    } catch (e) {
      message.error((e as Error).message);
    } finally {
      setRecycleLoading(false);
    }
  };

  const restoreRow = async (id: string) => {
    try {
      await api(`${writePath}/recycle/${encodeURIComponent(id)}/restore`, { method: "POST" });
      message.success(t("common.restored"));
      void loadRecycle();
      actionRef.current?.reload();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  const purgeRow = (id: string) => {
    Modal.confirm({
      title: t("common.purgeConfirm"),
      okButtonProps: { danger: true },
      onOk: async () => {
        try {
          await api(`${writePath}/recycle/${encodeURIComponent(id)}`, { method: "DELETE" });
          message.success(t("common.purged"));
          void loadRecycle();
        } catch (e) {
          message.error((e as Error).message);
        }
      },
    });
  };

  const exportXlsx = async () => {
    setBusy(true);
    try {
      downloadBlob(await apiBlob(`${writePath}/export.xlsx`), `${resource}.xlsx`);
    } catch (e) {
      message.error((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const importXlsx = async (file: File) => {
    setBusy(true);
    try {
      const content_base64 = await fileToBase64(file);
      const res = await api<ImportResult>(`${writePath}/import`, {
        method: "POST",
        body: JSON.stringify({ content_base64 }),
      });
      if (res.failed.length) {
        message.warning(
          t("common.importPartial", {
            created: res.created,
            failed: res.failed.length,
            row: res.failed[0].row,
            error: res.failed[0].error,
          }),
        );
      } else {
        message.success(t("common.imported", { created: res.created }));
      }
      actionRef.current?.reload();
    } catch (e) {
      message.error((e as Error).message);
    } finally {
      setBusy(false);
    }
    return false;
  };

  const runBatchDelete = () => {
    if (!selected.length) return;
    Modal.confirm({
      title: t("common.batchDeleteConfirm", { count: selected.length }),
      okButtonProps: { danger: true },
      onOk: async () => {
        try {
          const res = await api<{ deleted: number; failed: Array<{ id: string; error: string }> }>(
            `${writePath}/batch-delete`,
            { method: "POST", body: JSON.stringify({ ids: selected }) },
          );
          if (res.failed.length) {
            message.warning(
              t("common.batchDeletePartial", {
                deleted: res.deleted,
                failed: res.failed.length,
              }),
            );
          } else {
            message.success(t("common.batchDeleted", { count: res.deleted }));
          }
          setSelected([]);
          actionRef.current?.reload();
        } catch (e) {
          message.error((e as Error).message);
        }
      },
    });
  };

  const tableColumns: ProColumns<Record<string, unknown>>[] = [
    { title: t("common.search"), dataIndex: "q", hideInTable: true },
    ...columns.map((c) => ({
      title: c.title,
      dataIndex: c.dataIndex,
      ellipsis: true,
      hideInSearch: true,
      render: (_: unknown, row: Record<string, unknown>) => {
        const v = row[c.dataIndex];
        return Array.isArray(v) ? v.join(", ") : v == null ? "-" : String(v);
      },
    })),
    {
      title: t("common.operations"),
      valueType: "option",
      width: 160,
      hideInSearch: true,
      render: (_, row) => (
        <Space>
          {canEdit?.can !== false && (
            <a
              onClick={() => {
                setEditing(prepareInitial ? prepareInitial({ ...row }) : { ...row });
                setOpen(true);
              }}
            >
              {t("common.edit")}
            </a>
          )}
          {canDelete?.can !== false && (
            <PopconfirmDelete onConfirm={() => void onDelete(row)} />
          )}
        </Space>
      ),
    },
  ];

  return (
    <>
      <ProTable<Record<string, unknown>>
        headerTitle={title}
        rowKey={(r: Record<string, unknown>) => String(r[idField])}
        actionRef={actionRef}
        columns={tableColumns}
        columnsState={columnsState}
        search={{ labelWidth: "auto" }}
        options={{ density: true, reload: true }}
        pagination={{ pageSize: 20, showSizeChanger: true }}
        rowSelection={
          batchDelete
            ? {
                selectedRowKeys: selected,
                onChange: (keys: Key[]) => setSelected(keys.map(String)),
              }
            : undefined
        }
        request={async (params, sort) => {
          const current = Number(params.current ?? 1);
          const pageSize = Number(params.pageSize ?? 20);
          const qs = new URLSearchParams();
          qs.set("_start", String((current - 1) * pageSize));
          qs.set("_end", String(current * pageSize));
          if (params.q) qs.set("q", String(params.q));
          const sorter = Object.entries(sort ?? {})[0];
          if (sorter) {
            qs.set("_sort", sorter[0]);
            qs.set("_order", sorter[1] === "descend" ? "desc" : "asc");
          }
          try {
            const body = await api<ListResponse>(`${listPath}?${qs.toString()}`);
            return { data: body.data ?? [], total: body.total ?? 0, success: true };
          } catch (e) {
            message.error((e as Error).message);
            return { data: [], total: 0, success: false };
          }
        }}
        toolBarRender={() => [
          <ListViewBar key="views" api={listViews} />,
          excel ? (
            <Button
              key="export"
              icon={<DownloadOutlined />}
              loading={busy}
              onClick={() => void exportXlsx()}
            >
              {t("common.exportXlsx")}
            </Button>
          ) : null,
          excel && canCreate?.can !== false ? (
            <Upload
              key="import"
              accept=".xlsx"
              showUploadList={false}
              disabled={busy}
              beforeUpload={(file: File) => importXlsx(file)}
            >
              <Button icon={<UploadOutlined />} disabled={busy}>
                {t("common.importXlsx")}
              </Button>
            </Upload>
          ) : null,
          softDelete && canDelete?.can !== false ? (
            <Button
              key="recycle"
              icon={<RestOutlined />}
              onClick={() => {
                setRecycleOpen(true);
                void loadRecycle();
              }}
            >
              {t("common.recycle")}
            </Button>
          ) : null,
          batchDelete && canDelete?.can !== false && selected.length ? (
            <Button key="batch" danger onClick={runBatchDelete}>
              {t("common.batchDelete", { count: selected.length })}
            </Button>
          ) : null,
          canCreate?.can !== false ? (
            <Button
              key="create"
              type="primary"
              onClick={() => {
                setEditing(null);
                setOpen(true);
              }}
            >
              {t("common.create")}
            </Button>
          ) : null,
        ]}
        cardBordered
      />
      <ModalForm
        title={
          editing
            ? `${t("common.edit")} ${title}`
            : `${t("common.create")} ${title}`
        }
        open={open}
        modalProps={{
          destroyOnClose: true,
          onCancel: () => setOpen(false),
        }}
        initialValues={editing ?? undefined}
        onFinish={async (values) => {
          const raw = values as Record<string, unknown>;
          if (versionField && editing?.[versionField] != null) {
            raw[versionField] = editing[versionField];
          }
          const payload = toBody ? toBody(raw) : raw;
          try {
            if (editing?.[idField]) {
              await api(`${writePath}/${editing[idField]}`, {
                method: "PUT",
                body: JSON.stringify(payload),
              });
            } else {
              await api(writePath, {
                method: "POST",
                body: JSON.stringify(payload),
              });
            }
            message.success(t("common.saved"));
            setOpen(false);
            actionRef.current?.reload();
            return true;
          } catch (e) {
            message.error((e as Error).message);
            return false;
          }
        }}
      >
        {columns
          .filter((c) => c.editable !== false)
          .map((c) => {
            const editor = c.editor ?? { type: "text" as const };
            const rules = c.required ? [{ required: true }] : undefined;
            const key = c.dataIndex;
            switch (editor.type) {
              case "number":
                return <ProFormDigit key={key} name={key} label={c.title} rules={rules} />;
              case "switch":
                return <ProFormSwitch key={key} name={key} label={c.title} />;
              case "select":
                return (
                  <ProFormSelect
                    key={key}
                    name={key}
                    label={c.title}
                    rules={rules}
                    options={editor.options}
                    fieldProps={{
                      mode: editor.multiple ? "multiple" : undefined,
                      allowClear: editor.allowClear ?? true,
                    }}
                  />
                );
              case "asyncSelect":
                return (
                  <ProFormSelect
                    key={key}
                    name={key}
                    label={c.title}
                    rules={rules}
                    showSearch
                    fieldProps={{
                      mode: editor.multiple ? "multiple" : undefined,
                      allowClear: editor.allowClear ?? true,
                    }}
                    request={() => loadOptions(editor.endpoint, editor.labelField, editor.valueField)}
                  />
                );
              default:
                return <ProFormText key={key} name={key} label={c.title} rules={rules} />;
            }
          })}
      </ModalForm>
      {softDelete ? (
        <Modal
          open={recycleOpen}
          title={t("common.recycle")}
          footer={null}
          width={720}
          onCancel={() => setRecycleOpen(false)}
        >
          <Table
            rowKey={(r: Record<string, unknown>) => String(r[idField])}
            size="small"
            loading={recycleLoading}
            dataSource={recycleRows}
            locale={{ emptyText: t("common.recycleEmpty") }}
            pagination={false}
          >
            {columns.slice(0, 3).map((c) => (
              <Table.Column key={c.dataIndex} dataIndex={c.dataIndex} title={c.title} />
            ))}
            <Table.Column
              title={t("common.operations")}
              width={180}
              render={(_: unknown, row: Record<string, unknown>) => (
                <Space>
                  <Button size="small" onClick={() => void restoreRow(String(row[idField]))}>
                    {t("common.restore")}
                  </Button>
                  <Button size="small" danger onClick={() => purgeRow(String(row[idField]))}>
                    {t("common.purge")}
                  </Button>
                </Space>
              )}
            />
          </Table>
        </Modal>
      ) : null}
    </>
  );
}

function PopconfirmDelete({ onConfirm }: { onConfirm: () => void }) {
  const { t } = useTranslation();
  return (
    <a
      style={{ color: "#cf1322" }}
      onClick={(e) => {
        e.preventDefault();
        Modal.confirm({
          title: t("common.confirmDelete"),
          okButtonProps: { danger: true },
          onOk: onConfirm,
        });
      }}
    >
      {t("common.delete")}
    </a>
  );
}
