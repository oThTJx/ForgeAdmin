import {
  ApartmentOutlined,
  DeleteOutlined,
  EditOutlined,
  PlusOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { client } from "@/runtime/forge-client";
import { AdminPage } from "@/ui/AdminPage";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Drawer,
  Form,
  Input,
  Popconfirm,
  Select,
  Space,
  Table,
  Tag,
  Typography,
} from "antd";
import dayjs from "dayjs";
import { useState } from "react";
import { useTranslation } from "react-i18next";

type TenantRow = {
  id: string;
  name: string;
  status: "active" | "disabled";
  description?: string | null;
  created_at: number;
  updated_at: number;
  user_count: number;
  dept_count: number;
};

type TenantForm = {
  id: string;
  name: string;
  status: "active" | "disabled";
  description?: string;
};

const TENANT_ID_PATTERN = /^[a-z0-9][a-z0-9_-]{0,63}$/;
const DEFAULT_TENANT = "default";

function formatUnix(seconds: number): string {
  if (!seconds) return "—";
  return dayjs.unix(seconds).format("YYYY-MM-DD HH:mm");
}

export default function TenantsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<TenantForm>();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<TenantRow | null>(null);

  const tenantsQuery = useQuery({
    queryKey: adminQueryKeys.tenants.list(),
    queryFn: async () => {
      const res = await client.get<{ data: TenantRow[]; total: number }>(
        "/admin/tenants",
      );
      return res.data ?? [];
    },
    ...queryPolicy.page,
  });

  const invalidate = async () => {
    await queryClient.invalidateQueries({
      queryKey: adminQueryKeys.tenants.list(),
    });
  };

  const saveMutation = useMutation({
    mutationFn: async (values: TenantForm) => {
      const body = {
        id: values.id.trim(),
        name: values.name.trim(),
        status: values.status,
        description: values.description?.trim() || null,
      };
      if (editing) {
        await client.put(`/admin/tenants/${encodeURIComponent(editing.id)}`, body);
      } else {
        await client.post("/admin/tenants", body);
      }
    },
    onSuccess: async () => {
      message.success(t("common.saved"));
      setOpen(false);
      setEditing(null);
      form.resetFields();
      await invalidate();
    },
    onError: (err: Error) => message.error(err.message),
  });

  const deleteMutation = useMutation({
    mutationFn: (id: string) =>
      client.del(`/admin/tenants/${encodeURIComponent(id)}`),
    onSuccess: async () => {
      message.success(t("common.deleted"));
      await invalidate();
    },
    onError: (err: Error) => message.error(err.message),
  });

  const openCreate = () => {
    setEditing(null);
    form.resetFields();
    form.setFieldsValue({ id: "", name: "", status: "active", description: "" });
    setOpen(true);
  };

  const openEdit = (row: TenantRow) => {
    setEditing(row);
    form.setFieldsValue({
      id: row.id,
      name: row.name,
      status: row.status,
      description: row.description ?? "",
    });
    setOpen(true);
  };

  const rows = tenantsQuery.data ?? [];

  return (
    <AdminPage
      title={t("tenants.title")}
      extra={
        <Space>
          <Button
            icon={<ReloadOutlined />}
            onClick={() => void tenantsQuery.refetch()}
            loading={tenantsQuery.isFetching}
          >
            {t("common.refresh")}
          </Button>
          <Button type="primary" icon={<PlusOutlined />} onClick={openCreate}>
            {t("tenants.add")}
          </Button>
        </Space>
      }
    >
      <Typography.Paragraph type="secondary" style={{ marginTop: 0 }}>
        {t("tenants.hint")}
      </Typography.Paragraph>
      <Table
        className="fa-responsive-table"
        rowKey="id"
        loading={tenantsQuery.isFetching}
        dataSource={rows}
        columns={[
          {
            title: t("tenants.id"),
            dataIndex: "id",
            onCell: responsiveTableCell(t("tenants.id")),
            render: (value: string) => (
              <Space size={6}>
                <ApartmentOutlined aria-hidden />
                <Typography.Text code>{value}</Typography.Text>
              </Space>
            ),
          },
          {
            title: t("tenants.name"),
            dataIndex: "name",
            onCell: responsiveTableCell(t("tenants.name")),
          },
          {
            title: t("tenants.status"),
            dataIndex: "status",
            onCell: responsiveTableCell(t("tenants.status")),
            render: (value: string) => (
              <Tag color={value === "active" ? "success" : "default"}>
                {value === "active"
                  ? t("tenants.statusActive")
                  : t("tenants.statusDisabled")}
              </Tag>
            ),
          },
          {
            title: t("tenants.description"),
            dataIndex: "description",
            onCell: responsiveTableCell(t("tenants.description")),
            ellipsis: true,
          },
          {
            title: t("tenants.user_count"),
            dataIndex: "user_count",
            onCell: responsiveTableCell(t("tenants.user_count")),
          },
          {
            title: t("tenants.dept_count"),
            dataIndex: "dept_count",
            onCell: responsiveTableCell(t("tenants.dept_count")),
          },
          {
            title: t("tenants.updated_at"),
            dataIndex: "updated_at",
            onCell: responsiveTableCell(t("tenants.updated_at")),
            render: (value: number) => formatUnix(value),
          },
          {
            title: t("common.operations"),
            key: "actions",
            onCell: responsiveTableCell(t("common.operations")),
            render: (_: unknown, row: TenantRow) => {
              const isDefault = row.id === DEFAULT_TENANT;
              const blockedDelete =
                isDefault || row.user_count > 0 || row.dept_count > 0;
              return (
                <Space size={4}>
                  <Button
                    type="link"
                    size="small"
                    icon={<EditOutlined aria-hidden />}
                    onClick={() => openEdit(row)}
                  >
                    {t("common.edit")}
                  </Button>
                  <Popconfirm
                    title={t("tenants.deleteConfirm", { id: row.id })}
                    okText={t("common.delete")}
                    cancelText={t("common.cancel")}
                    disabled={blockedDelete}
                    onConfirm={() => deleteMutation.mutate(row.id)}
                  >
                    <Button
                      type="link"
                      size="small"
                      danger
                      icon={<DeleteOutlined aria-hidden />}
                      disabled={blockedDelete}
                      loading={
                        deleteMutation.isPending &&
                        deleteMutation.variables === row.id
                      }
                    >
                      {t("common.delete")}
                    </Button>
                  </Popconfirm>
                </Space>
              );
            },
          },
        ]}
      />

      <Drawer
        title={editing ? t("tenants.edit") : t("tenants.add")}
        open={open}
        onClose={() => {
          setOpen(false);
          setEditing(null);
        }}
        size={DIALOG_WIDTHS.formDrawer}
        destroyOnHidden
        extra={
          <Button
            type="primary"
            loading={saveMutation.isPending}
            onClick={() => form.submit()}
          >
            {t("common.save")}
          </Button>
        }
      >
        <Form
          form={form}
          layout="vertical"
          onFinish={(values) => saveMutation.mutate(values)}
          requiredMark="optional"
        >
          <Form.Item
            name="id"
            label={t("tenants.id")}
            extra={t("tenants.idHint")}
            rules={[
              { required: true },
              {
                pattern: TENANT_ID_PATTERN,
                message: t("tenants.idInvalid"),
              },
            ]}
          >
            <Input disabled={Boolean(editing)} data-testid="tenant-id" />
          </Form.Item>
          <Form.Item
            name="name"
            label={t("tenants.name")}
            rules={[{ required: true }]}
          >
            <Input data-testid="tenant-name" />
          </Form.Item>
          <Form.Item name="status" label={t("tenants.status")}>
            <Select
              options={[
                { value: "active", label: t("tenants.statusActive") },
                {
                  value: "disabled",
                  label: t("tenants.statusDisabled"),
                  disabled: editing?.id === DEFAULT_TENANT,
                },
              ]}
            />
          </Form.Item>
          <Form.Item name="description" label={t("tenants.description")}>
            <Input.TextArea rows={3} maxLength={500} showCount />
          </Form.Item>
        </Form>
      </Drawer>
    </AdminPage>
  );
}
