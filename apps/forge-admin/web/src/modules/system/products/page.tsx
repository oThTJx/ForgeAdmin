import { DeleteOutlined, EditOutlined, PlusOutlined } from "@ant-design/icons";
import { client } from "@/runtime/forge-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { TableColumnsType } from "antd";
import {
  Alert,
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
import {
  cascadeConfirmText,
  governanceWarning,
  type ProductUsage,
} from "./editor";

type ProductInclude = { app_key: string; disabled: string[] };
type ProductMenuScope = { app_key: string; menu_ids: string[] };
type ProductMenuMode = "all" | "explicit";

type ProductRow = {
  id: string;
  title: string;
  title_i18n?: Record<string, string>;
  icon?: string | null;
  sort?: number;
  home_path?: string;
  menu_mode?: ProductMenuMode;
  menu_scope?: ProductMenuScope[];
  apps: string[];
  includes: ProductInclude[];
  features: string[];
  /** Tenants holding this product (list-only usage counter). */
  tenant_count?: number;
  /** Roles carrying this product, system and business alike (list-only). */
  role_count?: number;
};

type AppMenu = {
  id: string;
  title: string;
  title_i18n?: Record<string, string>;
  parent_id: string | null;
  menu_type: string;
};
type PackOption = { id: string; title: string; required: boolean };
type AppOption = { app_key: string; title: string; packs: PackOption[]; menus: AppMenu[] };
type FeatureOption = { id: string; host_app?: string | null };

type ProductForm = {
  id: string;
  title: string;
  title_zh?: string;
  title_en?: string;
  icon?: string;
  sort?: number;
  home_path?: string;
  menu_mode?: ProductMenuMode;
  apps: string[];
  features?: string[];
};

function menuTitle(menu: AppMenu, locale: string): string {
  return menu.title_i18n?.[locale] ?? menu.title_i18n?.["zh-CN"] ?? menu.title;
}

function menuTreeData(menus: AppMenu[], locale: string): TreeDataNode[] {
  const children = new Map<string | null, AppMenu[]>();
  for (const menu of menus) {
    const parent = menu.parent_id ?? null;
    children.set(parent, [...(children.get(parent) ?? []), menu]);
  }
  const build = (parent: string | null): TreeDataNode[] =>
    (children.get(parent) ?? []).map((menu) => ({
      key: menu.id,
      title: menuTitle(menu, locale),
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
  const [disabledByApp, setDisabledByApp] = useState<Record<string, string[]>>({});
  const [menuByApp, setMenuByApp] = useState<Record<string, string[]>>({});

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
  const menuMode = (Form.useWatch("menu_mode", form) as ProductMenuMode | undefined) ?? "all";

  const menusOfApp = useCallback(
    (appKey: string) => apps.find((app) => app.app_key === appKey)?.menus ?? [],
    [apps],
  );
  const preselectMenus = useCallback(
    (appKeys: string[]) =>
      Object.fromEntries(appKeys.map((key) => [key, menusOfApp(key).map((menu) => menu.id)])),
    [menusOfApp],
  );

  const appLabel = useCallback(
    (appKey: string) => apps.find((app) => app.app_key === appKey)?.title ?? appKey,
    [apps],
  );

  // The ceiling the editor would save: every menu of the selected applications
  // in `all` mode, the checked ids in `explicit` mode. A ceiling without the
  // user / role management menus leaves the tenant without self-service, so the
  // editor warns — the warning never blocks the save.
  const warningText = governanceWarning(menuMode, apps, selectedApps, menuByApp, (key, params) =>
    String(t(key, params)),
  );

  const invalidate = useCallback(async () => {
    await queryClient.invalidateQueries({ queryKey: ["admin", "product-catalog"] });
  }, [queryClient]);

  const saveMutation = useMutation({
    mutationFn: async (values: ProductForm) => {
      const title = values.title.trim();
      const mode = values.menu_mode ?? "all";
      const menuScope =
        mode === "explicit"
          ? values.apps.map((app) => ({ app_key: app, menu_ids: menuByApp[app] ?? [] }))
          : [];
      if (mode === "explicit" && menuScope.some((scope) => scope.menu_ids.length === 0)) {
        throw new Error(
          t("products.menuScopeEmpty", { defaultValue: "每个应用至少选择一个菜单" }),
        );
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
        menu_mode: mode,
        menu_scope: menuScope,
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
      setEditingUsage({});
      form.resetFields();
      setDisabledByApp({});
      setMenuByApp({});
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

  /** Create saves straight away; an edit first confirms the cascade. */
  const submit = (values: ProductForm) => {
    if (!editingId) {
      saveMutation.mutate(values);
      return;
    }
    modal.confirm({
      title: t("products.cascadeTitle", { defaultValue: "保存并级联更新授权" }),
      content: cascadeConfirmText(editingUsage, (key, params) => String(t(key, params))),
      okText: t("common.save", { defaultValue: "保存" }),
      cancelText: t("common.cancel", { defaultValue: "取消" }),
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
      menu_mode: "all",
      apps: [],
      features: [],
    });
    setDisabledByApp({});
    setMenuByApp({});
    setOpen(true);
  };

  const openEdit = (row: ProductRow) => {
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
      menu_mode: row.menu_mode ?? "all",
      apps: row.apps,
      features: row.features ?? [],
    });
    setDisabledByApp(
      Object.fromEntries(row.includes.map((include) => [include.app_key, include.disabled])),
    );
    setMenuByApp(
      Object.fromEntries(
        (row.menu_scope ?? []).map((scope) => [scope.app_key, scope.menu_ids]),
      ),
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
        title: t("products.menuMode", { defaultValue: "菜单范围" }),
        key: "menu_mode",
        width: 140,
        render: (_: unknown, row: ProductRow) =>
          row.menu_mode === "explicit"
            ? t("products.menuExplicitCount", {
                count:
                  (row.menu_scope ?? []).reduce(
                    (total, scope) => total + scope.menu_ids.length,
                    0,
                  ),
                defaultValue: "勾选 {{count}} 项",
              })
            : t("products.menuAll", { defaultValue: "全部菜单" }),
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
            name="menu_mode"
            label={t("products.menuMode", { defaultValue: "菜单范围" })}
            extra={t("products.menuModeHint", {
              defaultValue: "选应用时默认全选；切换为按应用勾选后可收窄到部分菜单。",
            })}
          >
            <Select
              options={[
                { value: "all", label: t("products.menuAll", { defaultValue: "全部菜单" }) },
                {
                  value: "explicit",
                  label: t("products.menuExplicit", { defaultValue: "按应用勾选" }),
                },
              ]}
              onChange={(mode: ProductMenuMode) =>
                setMenuByApp(mode === "explicit" ? preselectMenus(selectedApps) : {})
              }
            />
          </Form.Item>
          {warningText && (
            <Alert
              type="warning"
              showIcon
              message={warningText}
              style={{ marginBottom: 16 }}
            />
          )}
          <Form.Item name="apps" label={t("products.apps", { defaultValue: "应用" })} rules={[{ required: true }]}>
            <Select
              mode="multiple"
              options={apps.map((app) => ({ value: app.app_key, label: app.title }))}
              onChange={(next: string[]) => {
                setDisabledByApp((current) =>
                  Object.fromEntries(Object.entries(current).filter(([key]) => next.includes(key))),
                );
                if (form.getFieldValue("menu_mode") === "explicit") {
                  setMenuByApp((current) => {
                    const merged: Record<string, string[]> = {};
                    for (const key of next) {
                      merged[key] =
                        current[key] ?? menusOfApp(key).map((menu) => menu.id);
                    }
                    return merged;
                  });
                }
                const kept = (form.getFieldValue("features") ?? []).filter((id: string) => {
                  const feature = features.find((item) => item.id === id);
                  return !feature?.host_app || next.includes(feature.host_app);
                });
                form.setFieldValue("features", kept);
              }}
            />
          </Form.Item>
          {menuMode === "explicit" &&
            selectedApps.map((appKey) => (
              <Form.Item
                key={`menus-${appKey}`}
                label={t("products.menuScope", {
                  app: appLabel(appKey),
                  defaultValue: `{{app}}：开放的菜单`,
                })}
              >
                <Tree
                  checkable
                  selectable={false}
                  defaultExpandAll
                  treeData={menuTreeData(menusOfApp(appKey), i18n.language)}
                  checkedKeys={menuByApp[appKey] ?? []}
                  onCheck={(keys) =>
                    setMenuByApp((current) => ({
                      ...current,
                      [appKey]: Array.isArray(keys)
                        ? (keys as string[])
                        : (keys.checked as string[]),
                    }))
                  }
                />
              </Form.Item>
            ))}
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
