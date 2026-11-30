import { DownloadOutlined, RestOutlined, UploadOutlined } from "@ant-design/icons";
import {
  Create,
  Edit,
  List,
  Show,
  useForm,
  useTable,
} from "@refinedev/antd";
import { useCan, useGetIdentity } from "@refinedev/core";
import { Button, Form, Input, InputNumber, Modal, Space, Table, Upload, message } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { api, apiBlob } from "../api";
import { useListViews } from "../list-views";
import { ListViewBar } from "../list-views-bar";

type ImportResult = {
  created: number;
  failed: Array<{ row: number; error: string }>;
};

type OrderRow = { id: string; title?: string; dept_id?: string | null };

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

function download(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.click();
  URL.revokeObjectURL(url);
}

export function OrderList() {
  const { t } = useTranslation();
  const { tableProps, tableQuery } = useTable({ resource: "orders" });
  const { data: identity } = useGetIdentity<{ id?: string }>();
  const { data: canImport } = useCan({ resource: "orders", action: "create" });
  const { data: canDelete } = useCan({ resource: "orders", action: "delete" });
  const [busy, setBusy] = useState(false);
  const [selected, setSelected] = useState<string[]>([]);
  const [recycleOpen, setRecycleOpen] = useState(false);
  const [recycleLoading, setRecycleLoading] = useState(false);
  const [recycleRows, setRecycleRows] = useState<OrderRow[]>([]);

  const columns = [
    { key: "id", label: "ID", node: <Table.Column key="id" dataIndex="id" title="ID" /> },
    {
      key: "title",
      label: t("orders.fieldTitle"),
      node: <Table.Column key="title" dataIndex="title" title={t("orders.fieldTitle")} />,
    },
    {
      key: "qty",
      label: t("orders.qty"),
      node: <Table.Column key="qty" dataIndex="qty" title={t("orders.qty")} />,
    },
    {
      key: "owner_id",
      label: t("orders.owner"),
      node: <Table.Column key="owner_id" dataIndex="owner_id" title={t("orders.owner")} />,
    },
    {
      key: "site",
      label: t("orders.site"),
      node: <Table.Column key="site" dataIndex="site" title={t("orders.site")} />,
    },
    {
      key: "dept_id",
      label: t("orders.dept"),
      node: <Table.Column key="dept_id" dataIndex="dept_id" title={t("orders.dept")} />,
    },
  ];
  const listViews = useListViews(
    identity?.id ? `${identity.id}:orders` : "orders",
    columns.map(({ key, label }) => ({ key, label })),
  );

  const loadRecycle = async () => {
    setRecycleLoading(true);
    try {
      const body = await api<{ data: OrderRow[] }>("/admin/orders/recycle");
      setRecycleRows(body.data ?? []);
    } catch (e) {
      message.error((e as Error).message);
    } finally {
      setRecycleLoading(false);
    }
  };

  const batchDelete = () => {
    if (!selected.length) return;
    Modal.confirm({
      title: t("orders.batchDeleteConfirm", { count: selected.length }),
      okButtonProps: { danger: true },
      onOk: async () => {
        try {
          const res = await api<{ deleted: number; failed: Array<{ id: string; error: string }> }>(
            "/admin/orders/batch-delete",
            { method: "POST", body: JSON.stringify({ ids: selected }) },
          );
          if (res.failed.length) {
            message.warning(
              t("orders.batchDeletePartial", {
                deleted: res.deleted,
                failed: res.failed.length,
              }),
            );
          } else {
            message.success(t("orders.batchDeleted", { count: res.deleted }));
          }
          setSelected([]);
          void tableQuery.refetch();
        } catch (e) {
          message.error((e as Error).message);
        }
      },
    });
  };

  const restoreRow = async (id: string) => {
    try {
      await api(`/admin/orders/recycle/${encodeURIComponent(id)}/restore`, { method: "POST" });
      message.success(t("orders.restored"));
      void loadRecycle();
      void tableQuery.refetch();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  const purgeRow = (id: string) => {
    Modal.confirm({
      title: t("orders.purgeConfirm"),
      okButtonProps: { danger: true },
      onOk: async () => {
        try {
          await api(`/admin/orders/recycle/${encodeURIComponent(id)}`, { method: "DELETE" });
          message.success(t("orders.purged"));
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
      download(await apiBlob("/admin/orders/export.xlsx"), "orders.xlsx");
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
      const res = await api<ImportResult>("/admin/orders/import", {
        method: "POST",
        body: JSON.stringify({ content_base64 }),
      });
      if (res.failed.length) {
        message.warning(
          t("orders.importPartial", {
            created: res.created,
            failed: res.failed.length,
            row: res.failed[0].row,
            error: res.failed[0].error,
          }),
        );
      } else {
        message.success(t("orders.imported", { created: res.created }));
      }
      void tableQuery.refetch();
    } catch (e) {
      message.error((e as Error).message);
    } finally {
      setBusy(false);
    }
    return false;
  };

  return (
    <List
      headerButtons={({ defaultButtons }) => (
        <Space>
          {defaultButtons}
          <Button icon={<DownloadOutlined />} loading={busy} onClick={() => void exportXlsx()}>
            {t("orders.exportXlsx")}
          </Button>
          {canImport ? (
            <Upload
              accept=".xlsx"
              showUploadList={false}
              disabled={busy}
              beforeUpload={(file) => importXlsx(file)}
            >
              <Button icon={<UploadOutlined />} disabled={busy}>
                {t("orders.importXlsx")}
              </Button>
            </Upload>
          ) : null}
          {canDelete ? (
            <Button
              icon={<RestOutlined />}
              onClick={() => {
                setRecycleOpen(true);
                void loadRecycle();
              }}
            >
              {t("orders.recycle")}
            </Button>
          ) : null}
          {canDelete && selected.length ? (
            <Button danger onClick={batchDelete}>
              {t("orders.batchDelete", { count: selected.length })}
            </Button>
          ) : null}
          <ListViewBar api={listViews} />
        </Space>
      )}
    >
      <Table
        {...tableProps}
        rowKey="id"
        rowSelection={{
          selectedRowKeys: selected,
          onChange: (keys) => setSelected(keys.map(String)),
        }}
      >
        {columns
          .filter((column) => listViews.visible.includes(column.key))
          .map((column) => column.node)}
      </Table>
      <Modal
        open={recycleOpen}
        title={t("orders.recycle")}
        footer={null}
        width={720}
        onCancel={() => setRecycleOpen(false)}
      >
        <Table
          rowKey="id"
          size="small"
          loading={recycleLoading}
          dataSource={recycleRows}
          locale={{ emptyText: t("orders.recycleEmpty") }}
          pagination={false}
        >
          <Table.Column dataIndex="id" title="ID" />
          <Table.Column dataIndex="title" title={t("orders.fieldTitle")} />
          <Table.Column dataIndex="dept_id" title={t("orders.dept")} />
          <Table.Column
            title={t("common.operations")}
            width={180}
            render={(_, row: OrderRow) => (
              <Space>
                <Button size="small" onClick={() => void restoreRow(row.id)}>
                  {t("orders.restore")}
                </Button>
                <Button size="small" danger onClick={() => purgeRow(row.id)}>
                  {t("orders.purge")}
                </Button>
              </Space>
            )}
          />
        </Table>
      </Modal>
    </List>
  );
}

function OrderForm() {
  const { t } = useTranslation();
  return (
    <>
      <Form.Item name="title" label={t("orders.fieldTitle")} rules={[{ required: true }]}>
        <Input />
      </Form.Item>
      <Form.Item name="qty" label={t("orders.qty")} rules={[{ required: true }]}>
        <InputNumber style={{ width: "100%" }} />
      </Form.Item>
      <Form.Item name="owner_id" label={t("orders.owner")}>
        <Input />
      </Form.Item>
      <Form.Item name="site" label={t("orders.site")}>
        <Input />
      </Form.Item>
      <Form.Item name="dept_id" label={t("orders.dept")}>
        <Input />
      </Form.Item>
      <Form.Item name="version" hidden>
        <InputNumber />
      </Form.Item>
    </>
  );
}

export function OrderCreate() {
  const { formProps, saveButtonProps } = useForm({ resource: "orders" });
  return (
    <Create saveButtonProps={saveButtonProps}>
      <Form {...formProps} layout="vertical">
        <OrderForm />
      </Form>
    </Create>
  );
}

export function OrderEdit() {
  const { formProps, saveButtonProps } = useForm({ resource: "orders" });
  return (
    <Edit saveButtonProps={saveButtonProps}>
      <Form {...formProps} layout="vertical">
        <OrderForm />
      </Form>
    </Edit>
  );
}

export function OrderShow() {
  const { formProps } = useForm({ resource: "orders", action: "edit" });
  return (
    <Show>
      <Form {...formProps} layout="vertical">
        <OrderForm />
      </Form>
    </Show>
  );
}
