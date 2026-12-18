import { DeleteOutlined, EditOutlined, PlusOutlined } from "@ant-design/icons";
import { client } from "@/runtime/forge-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { TableColumnsType } from "antd";
import {
  App,
  Button,
  Form,
  Input,
  InputNumber,
  Modal,
  Popconfirm,
  Select,
  Space,
  Table,
  Tag,
  Tree,
  Typography,
} from "antd";
import type { TreeDataNode } from "antd";
import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { AdminPage } from "@/ui/AdminPage";
import {
  availableCapabilityMenus,
  cascadeConfirmText,
  mergeCapabilitySelection,
  type EditorAppSource,
  type EditorHostedFeature,
  type EditorMenu,
  type ProductUsage,
} from "./editor";

type ProductRow = {
  id: string;
  title: string;
  title_i18n?: Record<string, string>;
  icon?: string | null;
  sort?: number;
  home_path?: string;
  apps: string[];
  features: string[];
  capability_menu_ids: string[];
  tenant_count?: number;
  role_count?: number;
};

type ProductOptions = {
  apps: EditorAppSource[];
  base_menus: EditorMenu[];
  capability_menus: EditorMenu[];
  hosted_features: EditorHostedFeature[];
};

type ProductForm = {
  id: string;
  title: string;
  title_zh?: string;
  title_en?: string;
  icon?: string;
  sort?: number;
  home_path?: string;
  apps: string[];
  features?: string[];
};

function menuTitle(menu: EditorMenu, locale: string): string {
  const i18n = (menu as { title_i18n?: Record<string, string> }).title_i18n;
  return i18n?.[locale] ?? i18n?.["zh-CN"] ?? menu.title ?? menu.id;
}

function menuTreeData(menus: EditorMenu[], locale: string): TreeDataNode[] {
  const children = new Map<string | null, EditorMenu[]>();
  for (const menu of menus) {
    const parent = menu.parent_id ?? null;
    children.set(parent, [...(children.get(parent) ?? []), menu]);
  }
  const build = (parent: string | null): TreeDataNode[] =>
    (children.get(parent) ?? []).map((menu) => ({
      key: menu.id,
      title: menuTitle(menu, locale),
      disableCheckbox: menu.menu_type === "dir",
      children: build(menu.id),
    }));
  return build(null);
}

export default function ProductsPage() {
  const { t, i18n } = useTranslation();
  const { message, modal } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<ProductForm>();
  const [open, setOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editingUsage, setEditingUsage] = useState<ProductUsage>({});
  const [capabilityIds, setCapabilityIds] = useState<string[]>([]);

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
      const body = await client.get<{ data: ProductOptions }>("/admin/product-catalog/options");
      return (
        body.data ?? {
          apps: [],
          base_menus: [],
          capability_menus: [],
          hosted_features: [],
        }
      );
    },
  });
  const apps = useMemo(() => options?.apps ?? [], [options]);
  const baseMenus = options?.base_menus ?? [];
  const hosted = useMemo(() => options?.hosted_features ?? [], [options]);
  const watchedApps = Form.useWatch("apps", form) as string[] | undefined;
  const watchedFeatures = Form.useWatch("features", form) as string[] | undefined;
  const selectedApps = useMemo(() => watchedApps ?? [], [watchedApps]);
  const selectedFeatures = useMemo(() => watchedFeatures ?? [], [watchedFeatures]);

  const available = useMemo(
    () => availableCapabilityMenus(apps, selectedApps, hosted, selectedFeatures),
    [apps, selectedApps, hosted, selectedFeatures],
  );

  const syncCapabilitySelection = useCallback(
    (nextApps: string[], nextFeatures: string[], newlyAdded: EditorMenu[]) => {
      const nextAvailable = availableCapabilityMenus(apps, nextApps, hosted, nextFeatures);
      setCapabilityIds((previous) =>
        mergeCapabilitySelection(previous, nextAvailable, newlyAdded),
      );
    },
    [apps, hosted],
  );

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
      // Recompute from the submitted form values — `useWatch` can lag one frame
      // behind Select `onChange`, which would otherwise drop newly injected Hosted pages.
      const submitAvailable = availableCapabilityMenus(
        apps,
        values.apps,
        hosted,
        values.features ?? [],
      );
      const availableIds = new Set(submitAvailable.map((menu) => menu.id));
      const capability_menu_ids = capabilityIds.filter((id) => availableIds.has(id));
      if (values.apps.length === 0) {
        throw new Error(t("products.appsRequired", { defaultValue: "Select at least one application" }));
      }
      if (capability_menu_ids.length === 0) {
        throw new Error(t("products.capabilityEmpty", { defaultValue: "Select at least one capability page" }));
      }
      const product = {
        id: values.id.trim(),
        title,
        title_i18n: {
          "zh-CN": values.title_zh?.trim() || title,
          "en-US": values.title_en?.trim() || title,
        },
        icon: values.icon?.trim() || null,
        sort: values.sort ?? 0,
        home_path: values.home_path?.trim() ?? "",
        apps: values.apps,
        features: values.features ?? [],
        capability_menu_ids,
        includes: [],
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
      setEditingUsage({});
      form.resetFields();
      setCapabilityIds([]);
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

  const submit = (values: ProductForm) => {
    if (!editingId) {
      saveMutation.mutate(values);
      return;
    }
    modal.confirm({
      title: t("products.cascadeTitle"),
      content: cascadeConfirmText(editingUsage, (key, params) => String(t(key, params))),
      okText: t("common.save"),
      cancelText: t("common.cancel"),
      onOk: () => saveMutation.mutate(values),
    });
  };

  const openCreate = () => {
    setEditingId(null);
    setEditingUsage({});
    form.resetFields();
    form.setFieldsValue({
      id: "",
      title: "",
      title_zh: "",
      title_en: "",
      icon: "",
      sort: 0,
      home_path: "",
      apps: [],
      features: [],
    });
    setCapabilityIds([]);
    setOpen(true);
  };

  const openEdit = useCallback(
    (row: ProductRow) => {
      setEditingId(row.id);
      setEditingUsage({ tenant_count: row.tenant_count, role_count: row.role_count });
      form.setFieldsValue({
        id: row.id,
        title: row.title,
        title_zh: row.title_i18n?.["zh-CN"] ?? row.title,
        title_en: row.title_i18n?.["en-US"] ?? row.title,
        icon: row.icon ?? "",
        sort: row.sort ?? 0,
        home_path: row.home_path ?? "",
        apps: row.apps,
        features: row.features ?? [],
      });
      setCapabilityIds(row.capability_menu_ids ?? []);
      setOpen(true);
    },
    [form],
  );

  const hostedOptions = useMemo(
    () =>
      hosted
        .filter(
          (feature) =>
            feature.host_apps.length === 0 ||
            feature.host_apps.some((host) => selectedApps.includes(host)),
        )
        .map((feature) => ({
          value: feature.id,
          label: feature.title ? `${feature.title} (${feature.id})` : feature.id,
        })),
    [hosted, selectedApps],
  );

  const columns = useMemo<TableColumnsType<ProductRow>>(
    () => [
      { title: "ID", dataIndex: "id", key: "id", width: 180 },
      { title: t("tenants.productTitle", { defaultValue: "名称" }), dataIndex: "title" },
      {
        title: t("products.apps"),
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
        title: t("products.features"),
        key: "features",
        width: 220,
        render: (_: unknown, row: ProductRow) =>
          (row.features ?? []).length ? (row.features ?? []).join(", ") : "-",
      },
      {
        title: t("products.capabilityMenus", { defaultValue: "能力菜单" }),
        key: "capability_menu_ids",
        width: 120,
        render: (_: unknown, row: ProductRow) =>
          (row.capability_menu_ids ?? []).length || 0,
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
    [appLabel, deleteMutation, openEdit, t],
  );

  return (
    <AdminPage
      extra={
        <Button type="primary" icon={<PlusOutlined />} onClick={openCreate}>
          {t("common.create", { defaultValue: "新建" })}
        </Button>
      }
    >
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
        width={DIALOG_WIDTHS.formDrawerWide}
        destroyOnHidden
      >
        <Form form={form} layout="vertical" onFinish={submit}>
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
          <Space size={12} style={{ display: "flex" }}>
            <Form.Item name="icon" label="图标" style={{ flex: 1 }}>
              <Input placeholder="ri:store-2-line" />
            </Form.Item>
            <Form.Item name="sort" label="排序" style={{ width: 110 }}>
              <InputNumber style={{ width: "100%" }} />
            </Form.Item>
            <Form.Item name="home_path" label="首页路径" style={{ flex: 1 }}>
              <Input placeholder="/biz/mall" />
            </Form.Item>
          </Space>
          <Form.Item
            label={t("products.baseMenus", { defaultValue: "底座菜单（只读）" })}
            extra={t("products.baseMenusHint", {
              defaultValue: "底座菜单随产品壳自动纳入，不写入产品",
            })}
          >
            <Tree
              checkable
              selectable={false}
              defaultExpandAll
              disabled
              treeData={menuTreeData(baseMenus, i18n.language)}
              checkedKeys={baseMenus.map((menu) => menu.id)}
            />
          </Form.Item>
          <Form.Item name="apps" label={t("products.apps")} rules={[{ required: true }]}>
            <Select
              mode="multiple"
              options={apps.map((app) => ({ value: app.app_key, label: app.title ?? app.app_key }))}
              onChange={(next: string[]) => {
                const previous = new Set(selectedApps);
                const addedApps = next.filter((key) => !previous.has(key));
                const newlyAdded = addedApps.flatMap(
                  (key) => apps.find((app) => app.app_key === key)?.menus ?? [],
                );
                const keptFeatures = (form.getFieldValue("features") ?? []).filter((id: string) => {
                  const feature = hosted.find((item) => item.id === id);
                  return (
                    !feature ||
                    feature.host_apps.length === 0 ||
                    feature.host_apps.some((host) => next.includes(host))
                  );
                });
                form.setFieldValue("features", keptFeatures);
                syncCapabilitySelection(next, keptFeatures, newlyAdded);
              }}
            />
          </Form.Item>
          {hostedOptions.length > 0 && (
            <Form.Item name="features" label={t("products.features")}>
              <Select
                mode="multiple"
                allowClear
                options={hostedOptions}
                onChange={(next: string[]) => {
                  const previous = new Set(selectedFeatures);
                  const added = next.filter((id) => !previous.has(id));
                  const newlyAdded = added.flatMap(
                    (id) => hosted.find((feature) => feature.id === id)?.menus ?? [],
                  );
                  syncCapabilitySelection(selectedApps, next, newlyAdded);
                }}
              />
            </Form.Item>
          )}
          {available.length > 0 && (
            <Form.Item
              label={t("products.capabilityMenus", { defaultValue: "能力菜单" })}
              extra={t("products.capabilityMenusHint", {
                defaultValue: "勾选 Hosted 模块后默认全选其菜单，可再取消单页",
              })}
            >
              <Tree
                checkable
                selectable={false}
                defaultExpandAll
                treeData={menuTreeData(available, i18n.language)}
                checkedKeys={capabilityIds.filter((id) =>
                  available.some((menu) => menu.id === id),
                )}
                onCheck={(keys) =>
                  setCapabilityIds(
                    Array.isArray(keys) ? (keys as string[]) : (keys.checked as string[]),
                  )
                }
              />
            </Form.Item>
          )}
          <Typography.Text type="secondary">
            {t("products.requiredHint")}
          </Typography.Text>
        </Form>
      </Modal>
    </AdminPage>
  );
}
