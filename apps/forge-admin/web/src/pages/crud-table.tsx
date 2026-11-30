import {
  ModalForm,
  ProFormText,
  ProTable,
  type ProColumns,
} from "@ant-design/pro-components";
import { Button, Popconfirm, Space, message } from "antd";
import { useCallback, useEffect, useState } from "react";
import { api } from "../api";

export type CrudColumn = {
  title: string;
  dataIndex: string;
  editable?: boolean;
  required?: boolean;
};

type Props = {
  title: string;
  listPath: string;
  writePath: string;
  columns: CrudColumn[];
  idField?: string;
  toBody?: (row: Record<string, unknown>) => unknown;
};

export function CrudTable({
  title,
  listPath,
  writePath,
  columns,
  idField = "id",
  toBody,
}: Props) {
  const [rows, setRows] = useState<Record<string, unknown>[]>([]);
  const [loading, setLoading] = useState(false);
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<Record<string, unknown> | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await api<{ data: Record<string, unknown>[] }>(listPath);
      setRows(body.data ?? []);
    } catch (e) {
      message.error((e as Error).message);
    } finally {
      setLoading(false);
    }
  }, [listPath]);

  useEffect(() => {
    void load();
  }, [load]);

  const onDelete = async (row: Record<string, unknown>) => {
    try {
      await api(`${writePath}/${row[idField]}`, { method: "DELETE" });
      message.success("已删除");
      await load();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  const tableColumns: ProColumns<Record<string, unknown>>[] = [
    ...columns.map((c) => ({
      title: c.title,
      dataIndex: c.dataIndex,
      ellipsis: true,
      render: (_: unknown, row: Record<string, unknown>) => {
        const v = row[c.dataIndex];
        return Array.isArray(v) ? v.join(", ") : v == null ? "-" : String(v);
      },
    })),
    {
      title: "操作",
      valueType: "option",
      width: 160,
      render: (_, row) => (
        <Space>
          <a
            onClick={() => {
              const values: Record<string, unknown> = { ...row };
              for (const c of columns) {
                const v = values[c.dataIndex];
                if (Array.isArray(v)) values[c.dataIndex] = v.join(", ");
              }
              setEditing(values);
              setOpen(true);
            }}
          >
            编辑
          </a>
          <Popconfirm title="确认删除？" onConfirm={() => void onDelete(row)}>
            <a style={{ color: "#cf1322" }}>删除</a>
          </Popconfirm>
        </Space>
      ),
    },
  ];

  return (
    <>
      <ProTable<Record<string, unknown>>
        headerTitle={title}
        rowKey={(r) => String(r[idField])}
        loading={loading}
        dataSource={rows}
        columns={tableColumns}
        search={false}
        options={{ density: true, reload: () => void load(), setting: true }}
        pagination={{ pageSize: 20, showSizeChanger: true }}
        toolBarRender={() => [
          <Button
            key="create"
            type="primary"
            onClick={() => {
              setEditing(null);
              setOpen(true);
            }}
          >
            新建
          </Button>,
        ]}
        cardBordered
      />
      <ModalForm
        title={editing ? `编辑${title}` : `新建${title}`}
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
            message.success("已保存");
            setOpen(false);
            await load();
            return true;
          } catch (e) {
            message.error((e as Error).message);
            return false;
          }
        }}
      >
        {columns
          .filter((c) => c.editable !== false)
          .map((c) => (
            <ProFormText
              key={c.dataIndex}
              name={c.dataIndex}
              label={c.title}
              rules={c.required ? [{ required: true }] : undefined}
            />
          ))}
      </ModalForm>
    </>
  );
}
