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
import { Button, Popconfirm, Space, message } from "antd";
import { useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import { useListViews } from "../list-views";
import { ListViewBar } from "../list-views-bar";

function resourceFromPath(path: string): string {
  const cleaned = path.replace(/^\//, "").replace(/^admin\//, "");
  return cleaned.split(/[/?]/)[0] || cleaned;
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
  toBody?: (row: Record<string, unknown>) => unknown;
  prepareInitial?: (row: Record<string, unknown>) => Record<string, unknown>;
};

type ListResponse = { data: Record<string, unknown>[]; total: number };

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
            <Popconfirm title={t("common.confirmDelete")} onConfirm={() => void onDelete(row)}>
              <a style={{ color: "#cf1322" }}>{t("common.delete")}</a>
            </Popconfirm>
          )}
        </Space>
      ),
    },
  ];

  return (
    <>
      <ProTable<Record<string, unknown>>
        headerTitle={title}
        rowKey={(r) => String(r[idField])}
        actionRef={actionRef}
        columns={tableColumns}
        columnsState={columnsState}
        search={{ labelWidth: "auto" }}
        options={{ density: true, reload: true }}
        pagination={{ pageSize: 20, showSizeChanger: true }}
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
          const payload = toBody
            ? toBody(values as Record<string, unknown>)
            : values;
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
    </>
  );
}
