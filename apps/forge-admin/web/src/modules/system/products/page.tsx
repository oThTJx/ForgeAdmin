import { DeleteOutlined, EditOutlined, PlusOutlined } from "@ant-design/icons";
import { client } from "@/runtime/forge-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { TableColumnsType } from "antd";
import {
  App,
  Button,
  Form,
  Input,
  Modal,
  Popconfirm,
  Select,
  Space,
  Table,
  Tag,
  Typography,
} from "antd";
import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

type ProductInclude = { app_key: string; disabled: string[] };

type ProductRow = {
  id: string;
  title: string;
  title_i18n?: Record<string, string>;
  apps: string[];
  includes: ProductInclude[];
  features: string[];
};

type PackOption = { id: string; title: string; required: boolean };
type AppOption = { app_key: string; title: string; packs: PackOption[] };
type FeatureOption = { id: string; host_app?: string | null };

type ProductForm = {
  id: string;
  title: string;
  title_zh?: string;
  title_en?: string;
  apps: string[];
  features?: string[];
};

export default function ProductsPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<ProductForm>();
  const [open, setOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [disabledByApp, setDisabledByApp] = useState<Record<string, string[]>>({});

  const { data: products = [], isLoading } = useQuery({
    queryKey: ["admin", "product-catalog"],
    queryFn: async () => {
      const body = await client.get<{ data: ProductRow[] }>("/admin/product-catalog");
      return body.data ?? [];
    },
  });
  const { data: options } = useQuery({
    queryKey: ["admin", "product-catalog", "options"],
    queryFn: async () => {
      const body = await client.get<{ data: { apps: AppOption[]; features: FeatureOption[] } }>(
        "/admin/product-catalog/options",
      );
      return body.data ?? { apps: [], features: [] };
    },
  });
  const apps = options?.apps ?? [];
  const features = options?.features ?? [];
  const selectedApps = (Form.useWatch("apps", form) as string[] | undefined) ?? [];

  const appLabel = useCallback(
    (appKey: string) => apps.find((app) => app.app_key === appKey)?.title ?? appKey,
    [apps],
  );

  const invalidate = useCallback(async () => {
    await queryClient.invalidateQueries({ queryKey: ["admin", "product-catalog"] });
  }, [queryClient]);

  const saveMutation = useMutation({
    mutationFn: async (values: ProductForm) => {
      const title = values.title.trim();
      const product = {
        id: values.id.trim(),
        title,
        title_i18n: {
          "zh-CN": values.title_zh?.trim() || title,
          "en-US": values.title_en?.trim() || title,
        },
        apps: values.apps,
        features: values.features ?? [],
        includes: values.apps
          .filter((app) => (disabledByApp[app] ?? []).length > 0)
          .map((app) => ({ app_key: app, disabled: disabledByApp[app] })),
      };
      if (editingId) {
        await client.put(`/admin/product-catalog/${encodeURIComponent(editingId)}`, product);
      } else {
        await client.post("/admin/product-catalog", product);
      }
    },
    onSuccess: async () => {
      message.success(t("common.saved"));
      setOpen(false);
      setEditingId(null);
      form.resetFields();
      setDisabledByApp({});
      await invalidate();
    },
    onError: (error: Error) => message.error(error.message),
  });

  const deleteMutation = useMutation({
    mutationFn: (id: string) =>
      client.del(`/admin/product-catalog/${encodeURIComponent(id)}`),
    onSuccess: async () => {
      message.success(t("common.deleted"));
      await invalidate();
    },
    onError: (error: Error) => message.error(error.message),
  });

  const openCreate = () => {
    setEditingId(null);
    form.resetFields();
    form.setFieldsValue({
      id: "",
      title: "",
      title_zh: "",
      title_en: "",
      apps: [],
      features: [],
    });
    setDisabledByApp({});
    setOpen(true);
  };

  const openEdit = (row: ProductRow) => {
    setEditingId(row.id);
    form.setFieldsValue({
      id: row.id,
      title: row.title,
      title_zh: row.title_i18n?.["zh-CN"] ?? row.title,
      title_en: row.title_i18n?.["en-US"] ?? row.title,
      apps: row.apps,
      features: row.features ?? [],
    });
    setDisabledByApp(
      Object.fromEntries(row.includes.map((include) => [include.app_key, include.disabled])),
    );
    setOpen(true);
  };

  const columns = useMemo<TableColumnsType<ProductRow>>(
    () => [
      { title: "ID", dataIndex: "id", key: "id", width: 180 },
      { title: t("tenants.productTitle", { defaultValue: "名称" }), dataIndex: "title" },
      {
        title: t("products.apps", { defaultValue: "应用" }),
        key: "apps",
        render: (_: unknown, row: ProductRow) => (
          <Space size={4} wrap>
            {row.apps.map((app) => (
              <Tag key={app}>{appLabel(app)}</Tag>
            ))}
          </Space>
        ),
      },
      {
        title: t("products.features", { defaultValue: "Hosted 插件" }),
        key: "features",
        width: 220,
        render: (_: unknown, row: ProductRow) =>
          (row.features ?? []).length ? (row.features ?? []).join(", ") : "-",
      },
      {
        title: t("products.includes", { defaultValue: "壳裁剪" }),
        key: "includes",
        width: 220,
        render: (_: unknown, row: ProductRow) =>
          row.includes.length === 0
            ? "-"
            : row.includes
                .map((include) => `${appLabel(include.app_key)}: ${include.disabled.join(", ")}`)
                .join(" / "),
      },
      {
        title: t("common.actions", { defaultValue: "操作" }),
        key: "actions",
        width: 140,
        render: (_: unknown, row: ProductRow) => (
          <Space size={4}>
            <Button
              type="link"
              size="small"
              icon={<EditOutlined />}
              onClick={() => openEdit(row)}
            />
            <Popconfirm
              title={t("common.confirmDelete", { defaultValue: "确认删除？" })}
              onConfirm={() => deleteMutation.mutate(row.id)}
            >
              <Button type="link" size="small" danger icon={<DeleteOutlined />} />
            </Popconfirm>
          </Space>
        ),
      },
    ],
    [appLabel, deleteMutation, t],
  );

  return (
    <div>
      <Space style={{ marginBottom: 16 }}>
        <Button type="primary" icon={<PlusOutlined />} onClick={openCreate}>
          {t("common.create", { defaultValue: "新建" })}
        </Button>
      </Space>
      <Table<ProductRow>
        rowKey="id"
        loading={isLoading}
        dataSource={products}
        columns={columns}
        pagination={false}
        size="middle"
      />

      <Modal
        open={open}
        title={editingId ? t("common.edit", { defaultValue: "编辑" }) : t("common.create", { defaultValue: "新建" })}
        onCancel={() => setOpen(false)}
        onOk={() => form.submit()}
        confirmLoading={saveMutation.isPending}
        width={720}
        destroyOnClose
      >
        <Form form={form} layout="vertical" onFinish={(values) => saveMutation.mutate(values)}>
          <Form.Item name="id" label="ID" rules={[{ required: true }]}>
            <Input disabled={Boolean(editingId)} placeholder="commerce.suite" />
          </Form.Item>
          <Form.Item name="title" label={t("tenants.productTitle", { defaultValue: "名称" })} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Space size={12} style={{ display: "flex" }}>
            <Form.Item name="title_zh" label="中文名" style={{ flex: 1 }}>
              <Input />
            </Form.Item>
            <Form.Item name="title_en" label="English" style={{ flex: 1 }}>
              <Input />
            </Form.Item>
          </Space>
          <Form.Item name="apps" label={t("products.apps", { defaultValue: "应用" })} rules={[{ required: true }]}>
            <Select
              mode="multiple"
              options={apps.map((app) => ({ value: app.app_key, label: app.title }))}
              onChange={(next: string[]) => {
                setDisabledByApp((current) =>
                  Object.fromEntries(Object.entries(current).filter(([key]) => next.includes(key))),
                );
                const kept = (form.getFieldValue("features") ?? []).filter((id: string) => {
                  const feature = features.find((item) => item.id === id);
                  return !feature?.host_app || next.includes(feature.host_app);
                });
                form.setFieldValue("features", kept);
              }}
            />
          </Form.Item>
          {features.length > 0 && (
            <Form.Item
              name="features"
              label={t("products.features", { defaultValue: "Hosted 插件" })}
            >
              <Select
                mode="multiple"
                allowClear
                options={features
                  .filter(
                    (feature) =>
                      !feature.host_app || selectedApps.includes(feature.host_app),
                  )
                  .map((feature) => ({
                    value: feature.id,
                    label: feature.host_app
                      ? `${feature.id} (${feature.host_app})`
                      : feature.id,
                  }))}
              />
            </Form.Item>
          )}
          {selectedApps.map((appKey) => {
            const packs = (apps.find((app) => app.app_key === appKey)?.packs ?? []).filter(
              (pack) => !pack.required,
            );
            if (packs.length === 0) return null;
            return (
              <Form.Item
                key={appKey}
                label={t("products.disablePacks", {
                  app: appLabel(appKey),
                  defaultValue: `{{app}}：禁用的可选切片`,
                })}
              >
                <Select
                  mode="multiple"
                  allowClear
                  placeholder={t("products.keepAllPacks", { defaultValue: "默认全部启用" })}
                  options={packs.map((pack) => ({ value: pack.id, label: pack.title }))}
                  value={disabledByApp[appKey] ?? []}
                  onChange={(next: string[]) =>
                    setDisabledByApp((current) => ({ ...current, [appKey]: next }))
                  }
                />
              </Form.Item>
            );
          })}
          <Typography.Text type="secondary">
            {t("products.requiredHint", {
              defaultValue: "required 切片不可禁用；多产品时仅当所有产品都禁用才生效。",
            })}
          </Typography.Text>
        </Form>
      </Modal>
    </div>
  );
}
