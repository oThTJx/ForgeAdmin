import { PlusOutlined, ReloadOutlined } from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/admin";
import { adminQueryKeys } from "@/admin/query/keys";
import { queryPolicy } from "@/admin/query/policies";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Drawer,
  Form,
  Input,
  Select,
  Space,
  Switch,
  Table,
  Tag,
  Typography,
} from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/components/AdminPage";
import { aiAdminApi } from "./api";
import { SUPPORTED_OPERATIONS } from "./presets";
import {
  invalidateAiBudgetPolicies,
  invalidateAiOverview,
  invalidateAiRoutes,
} from "./query";
import { RouteResolvePreview } from "./RouteResolvePreview";
import {
  moveTarget,
  parseRouteKey,
  validateRouteTargets,
  type RouteTargetDraft,
} from "./routeKey";
import type { AiBudgetPolicy, AiModelDeployment, AiRouteDefinition } from "./types";

type RouteForm = {
  key: string;
  owner: string;
  operation: string;
  version: number;
  tenant_id?: string;
  admission?: string;
  prompt_key?: string;
  budget_id?: string;
  budget_micros?: number | string;
};

export function RoutesPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<RouteForm>();
  const [open, setOpen] = useState(false);
  const [targets, setTargets] = useState<RouteTargetDraft[]>([]);
  const [editing, setEditing] = useState<AiRouteDefinition | null>(null);

  const routesQuery = useQuery({
    queryKey: adminQueryKeys.ai.routes(),
    queryFn: async () => {
      const res = await aiAdminApi.listRoutes();
      return (res.items ?? []) as AiRouteDefinition[];
    },
    ...queryPolicy.page,
  });

  const modelsQuery = useQuery({
    queryKey: adminQueryKeys.ai.models(),
    queryFn: async () => {
      const res = await aiAdminApi.listModels();
      return (res.items ?? []) as AiModelDeployment[];
    },
    ...queryPolicy.reference,
  });

  const budgetsQuery = useQuery({
    queryKey: adminQueryKeys.ai.budgetPolicies(),
    queryFn: async () => {
      const res = await aiAdminApi.listBudgetPolicies();
      return (res.items ?? []) as AiBudgetPolicy[];
    },
    ...queryPolicy.page,
  });

  const saveMutation = useMutation({
    mutationFn: async (values: RouteForm) => {
      const parsed = parseRouteKey(values.key.trim());
      if (!parsed.ok) {
        throw new Error(t(`ai.routeKeyError.${parsed.code}`));
      }
      const targetCheck = validateRouteTargets(targets);
      if (!targetCheck.ok) {
        throw new Error(t(`ai.routeTargetError.${targetCheck.reason}`));
      }
      const budgetMicros =
        values.budget_micros === undefined || values.budget_micros === ""
          ? null
          : Number(values.budget_micros);
      if (values.budget_id && budgetMicros != null && !Number.isNaN(budgetMicros)) {
        await aiAdminApi.upsertBudgetPolicy({
          id: values.budget_id,
          version: 1,
          route: parsed.key,
          budget_micros: budgetMicros,
          tenant_id: values.tenant_id || null,
        });
      }
      const body: AiRouteDefinition = {
        key: parsed.key,
        owner: values.owner,
        operation: values.operation,
        targets,
        version: values.version || 1,
        tenant_id: values.tenant_id || null,
        admission: values.admission || null,
        prompt_binding: values.prompt_key
          ? { prompt_key: values.prompt_key }
          : null,
      };
      await aiAdminApi.upsertRoute(body);
      return body;
    },
    onSuccess: async () => {
      message.success(t("ai.saved"));
      setOpen(false);
      setEditing(null);
      form.resetFields();
      await Promise.all([
        invalidateAiRoutes(queryClient),
        invalidateAiBudgetPolicies(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const openCreate = () => {
    setEditing(null);
    setTargets([]);
    form.setFieldsValue({
      key: "",
      owner: "platform",
      operation: "chat",
      version: 1,
    });
    setOpen(true);
  };

  const openEdit = (row: AiRouteDefinition) => {
    setEditing(row);
    setTargets(row.targets.map((t) => ({ ...t })));
    form.setFieldsValue({
      key: row.key,
      owner: row.owner,
      operation: row.operation,
      version: row.version,
      tenant_id: row.tenant_id ?? undefined,
      admission: row.admission ?? undefined,
      prompt_key: row.prompt_binding?.prompt_key,
      budget_id: budgetsQuery.data?.find((b) => b.route === row.key)?.id,
      budget_micros: budgetsQuery.data?.find((b) => b.route === row.key)?.budget_micros,
    });
    setOpen(true);
  };

  const rows = routesQuery.data ?? [];

  return (
    <AdminPage
      title={t("ai.routesTitle")}
      subtitle={t("ai.routesHint")}
      extra={
        <Space>
          <Button
            icon={<ReloadOutlined />}
            onClick={() => void routesQuery.refetch()}
            loading={routesQuery.isFetching}
          >
            {t("ai.refresh")}
          </Button>
          <Button type="primary" icon={<PlusOutlined />} onClick={openCreate}>
            {t("ai.addRoute")}
          </Button>
        </Space>
      }
    >
      <Table
        rowKey="key"
        loading={routesQuery.isFetching}
        dataSource={rows}
        columns={[
          {
            title: t("ai.routeKey"),
            dataIndex: "key",
            render: (v: string) => <Typography.Text code>{v}</Typography.Text>,
          },
          { title: t("ai.owner"), dataIndex: "owner" },
          {
            title: t("ai.operation"),
            dataIndex: "operation",
            render: (v: string) => <Tag>{v}</Tag>,
          },
          {
            title: t("ai.targets"),
            dataIndex: "targets",
            render: (targets: RouteTargetDraft[]) =>
              targets.map((t) => t.deployment_id).join(", ") || "—",
          },
          {
            title: t("ai.actions"),
            key: "actions",
            render: (_: unknown, row: AiRouteDefinition) => (
              <Button size="small" onClick={() => openEdit(row)}>
                {t("ai.edit")}
              </Button>
            ),
          },
        ]}
      />

      <RouteResolvePreview />

      <Drawer
        title={editing ? t("ai.editRoute") : t("ai.addRoute")}
        open={open}
        onClose={() => {
          setOpen(false);
          setEditing(null);
        }}
        width={DIALOG_WIDTHS.detailDrawer}
        destroyOnHidden
        extra={
          <Button type="primary" loading={saveMutation.isPending} onClick={() => form.submit()}>
            {t("ai.save")}
          </Button>
        }
      >
        <Form form={form} layout="vertical" onFinish={(v) => saveMutation.mutate(v)}>
          <Form.Item
            name="key"
            label={t("ai.routeKey")}
            rules={[
              { required: true },
              {
                validator: async (_, value) => {
                  const parsed = parseRouteKey(String(value ?? "").trim());
                  if (!parsed.ok) {
                    throw new Error(t(`ai.routeKeyError.${parsed.code}`));
                  }
                },
              },
            ]}
          >
            <Input data-testid="route-key" disabled={Boolean(editing)} />
          </Form.Item>
          <Form.Item name="owner" label={t("ai.owner")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="operation" label={t("ai.operation")} rules={[{ required: true }]}>
            <Select
              options={SUPPORTED_OPERATIONS.map((op) => ({ value: op, label: op }))}
            />
          </Form.Item>
          <Form.Item name="version" label={t("ai.version")} hidden>
            <Input />
          </Form.Item>
          <Form.Item name="tenant_id" label={t("ai.tenantId")}>
            <Input />
          </Form.Item>
          <Form.Item name="prompt_key" label={t("ai.promptBinding")}>
            <Input />
          </Form.Item>
          <Form.Item name="admission" label={t("ai.admissionPolicy")}>
            <Input />
          </Form.Item>
          <Typography.Title level={5}>{t("ai.targets")}</Typography.Title>
          <Space direction="vertical" style={{ width: "100%" }}>
            {targets.map((target, index) => (
              <Space key={`${target.deployment_id}-${index}`} wrap>
                <Select
                  style={{ width: 220 }}
                  value={target.deployment_id || undefined}
                  placeholder={t("ai.deployment")}
                  options={(modelsQuery.data ?? []).map((m) => ({
                    value: m.id,
                    label: `${m.alias} (${m.id})`,
                  }))}
                  onChange={(id) => {
                    const next = targets.slice();
                    next[index] = { ...target, deployment_id: id };
                    setTargets(next);
                  }}
                />
                <Switch
                  checked={target.enabled}
                  checkedChildren={t("ai.enabled")}
                  unCheckedChildren={t("ai.disabled")}
                  onChange={(enabled) => {
                    const next = targets.slice();
                    next[index] = { ...target, enabled };
                    setTargets(next);
                  }}
                />
                <Button
                  size="small"
                  disabled={index === 0}
                  onClick={() => setTargets((prev) => moveTarget(prev, index, -1))}
                >
                  ↑
                </Button>
                <Button
                  size="small"
                  disabled={index === targets.length - 1}
                  onClick={() => setTargets((prev) => moveTarget(prev, index, 1))}
                >
                  ↓
                </Button>
                <Button
                  size="small"
                  danger
                  onClick={() =>
                    setTargets((prev) => prev.filter((_, i) => i !== index))
                  }
                >
                  {t("ai.delete")}
                </Button>
              </Space>
            ))}
            <Button
              onClick={() =>
                setTargets((prev) => [...prev, { deployment_id: "", enabled: true }])
              }
            >
              {t("ai.addTarget")}
            </Button>
          </Space>
          <Typography.Title level={5}>{t("ai.budgetPolicy")}</Typography.Title>
          <Form.Item name="budget_id" label={t("ai.budgetId")}>
            <Input data-testid="budget-id" placeholder={t("ai.budgetIdHint")} />
          </Form.Item>
          <Form.Item name="budget_micros" label={t("ai.budgetMicros")}>
            <Input data-testid="budget-micros" inputMode="numeric" />
          </Form.Item>
          <Select
            allowClear
            style={{ width: "100%", marginBottom: 16 }}
            placeholder={t("ai.selectExistingBudget")}
            options={(budgetsQuery.data ?? []).map((b) => ({
              value: b.id,
              label: `${b.id} (${b.budget_micros})`,
            }))}
            onChange={(id) => {
              const row = budgetsQuery.data?.find((b) => b.id === id);
              if (row) {
                form.setFieldsValue({
                  budget_id: row.id,
                  budget_micros: row.budget_micros,
                });
              }
            }}
          />
        </Form>
      </Drawer>
    </AdminPage>
  );
}
