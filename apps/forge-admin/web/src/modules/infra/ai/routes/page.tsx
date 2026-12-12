import {
  ArrowDownOutlined,
  ArrowUpOutlined,
  BranchesOutlined,
  DeleteOutlined,
  PlusOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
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
import {
  AiCodeValue,
  AiDataSurface,
  AiEmptyState,
  AiEntityIdentity,
  AiOperationTag,
  AiPageToolbar,
  AiSection,
  AiWorkspaceSummary,
} from "../AiUi";
import { aiAdminApi } from "../api";
import { SUPPORTED_OPERATIONS } from "../presets";
import {
  invalidateAiBudgetPolicies,
  invalidateAiOverview,
  invalidateAiRoutes,
} from "../query";
import { RouteResolvePreview } from "../RouteResolvePreview";
import {
  moveTarget,
  parseRouteKey,
  validateRouteTargets,
  type RouteTargetDraft,
} from "../routeKey";
import type { AiBudgetPolicy, AiModelDeployment, AiRouteDefinition } from "../types";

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

export default function RoutesPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [form] = Form.useForm<RouteForm>();
  const [open, setOpen] = useState(false);
  const [targets, setTargets] = useState<RouteTargetDraft[]>([]);
  const [editing, setEditing] = useState<AiRouteDefinition | null>(null);
  const [previewKey, setPreviewKey] = useState<string>();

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
        budget_policy_id: values.budget_id || null,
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
    setTargets(row.targets.map((target) => ({ ...target })));
    form.setFieldsValue({
      key: row.key,
      owner: row.owner,
      operation: row.operation,
      version: row.version,
      tenant_id: row.tenant_id ?? undefined,
      admission: row.admission ?? undefined,
      prompt_key: row.prompt_binding?.prompt_key,
      budget_id:
        row.budget_policy_id ??
        budgetsQuery.data?.find((budget) => budget.route === row.key)?.id,
      budget_micros: budgetsQuery.data?.find(
        (budget) =>
          budget.id === row.budget_policy_id || budget.route === row.key,
      )?.budget_micros,
    });
    setOpen(true);
  };

  const rows = routesQuery.data ?? [];
  const modelName = (id: string) =>
    modelsQuery.data?.find((model) => model.id === id)?.alias ?? id;
  const budgetFor = (key: string) =>
    budgetsQuery.data?.find((budget) => budget.route === key);
  const boundCount = rows.filter((row) => row.targets.length > 0).length;
  const budgetedCount = rows.filter((row) => Boolean(budgetFor(row.key))).length;

  return (
    <AdminPage
      className="fa-ai-page"
      title={t("ai.routesTitle")}
      extra={
        <AiPageToolbar>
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
        </AiPageToolbar>
      }
    >
      <div className="fa-ai-workspace">
        <AiWorkspaceSummary
          icon={<BranchesOutlined />}
          title={t("ai.routesTitle")}
          description={t("ai.routesHint")}
          metrics={[
            { label: t("ai.metric.routes"), value: rows.length },
            { label: t("ai.metric.boundRoutes"), value: boundCount },
            { label: t("ai.metric.budgetedRoutes"), value: budgetedCount },
          ]}
        />
        <AiDataSurface>
          <Table
            className="fa-responsive-table"
            rowKey="key"
            loading={routesQuery.isFetching}
            dataSource={rows}
            locale={{
              emptyText: (
                <AiEmptyState
                  title={t("ai.emptyRoutesTitle")}
                  description={t("ai.emptyRoutesBody")}
                  action={
                    <Button type="primary" onClick={openCreate}>
                      {t("ai.addRoute")}
                    </Button>
                  }
                />
              ),
            }}
            columns={[
          {
            title: t("ai.routeKey"),
            dataIndex: "key",
            onCell: responsiveTableCell(t("ai.routeKey")),
            render: (value: string, row: AiRouteDefinition) => (
              <AiEntityIdentity
                title={<AiCodeValue>{value}</AiCodeValue>}
                subtitle={`${t("ai.owner")}: ${row.owner}`}
                meta={
                  <>
                    <AiOperationTag operation={row.operation} />
                    {row.tenant_id ? <Tag>{row.tenant_id}</Tag> : null}
                  </>
                }
              />
            ),
          },
          {
            title: t("ai.targets"),
            dataIndex: "targets",
            onCell: responsiveTableCell(t("ai.targets")),
            render: (routeTargets: RouteTargetDraft[]) => (
              <div className="fa-ai-target-chain">
                {routeTargets.length === 0
                  ? "—"
                  : routeTargets.map((target, index) => (
                      <span key={`${target.deployment_id}-${index}`}>
                        <Tag color={target.enabled ? "default" : "default"}>
                          {index + 1}. {modelName(target.deployment_id)}
                        </Tag>
                        {index < routeTargets.length - 1 ? (
                          <span className="fa-ai-target-arrow">→</span>
                        ) : null}
                      </span>
                    ))}
              </div>
            ),
          },
          {
            title: t("ai.sectionBindings"),
            key: "bindings",
            onCell: responsiveTableCell(t("ai.sectionBindings")),
            render: (_: unknown, row: AiRouteDefinition) => (
              <Space wrap size={4}>
                {row.prompt_binding?.prompt_key ? (
                  <Tag>{row.prompt_binding.prompt_key}</Tag>
                ) : (
                  <Typography.Text type="secondary">—</Typography.Text>
                )}
                {budgetFor(row.key) ? <Tag>{t("ai.budgetPolicy")}</Tag> : null}
              </Space>
            ),
          },
          {
            title: t("ai.actions"),
            key: "actions",
            onCell: responsiveTableCell(t("ai.actions")),
            render: (_: unknown, row: AiRouteDefinition) => (
              <Space>
                <Button size="small" onClick={() => setPreviewKey(row.key)}>
                  {t("ai.previewRoute")}
                </Button>
                <Button size="small" onClick={() => openEdit(row)}>
                  {t("ai.edit")}
                </Button>
              </Space>
            ),
          },
            ]}
          />
        </AiDataSurface>
      </div>

      <RouteResolvePreview routeKey={previewKey} />

      <Drawer
        title={editing ? t("ai.editRoute") : t("ai.addRoute")}
        open={open}
        onClose={() => {
          setOpen(false);
          setEditing(null);
        }}
        size={DIALOG_WIDTHS.formDrawerWide}
        destroyOnHidden
        extra={
          <Button type="primary" loading={saveMutation.isPending} onClick={() => form.submit()}>
            {t("ai.save")}
          </Button>
        }
      >
        <Form form={form} layout="vertical" onFinish={(values) => saveMutation.mutate(values)} requiredMark="optional">
          <AiSection title={t("ai.sectionIdentity")} description={t("ai.routesHint")}>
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
                options={SUPPORTED_OPERATIONS.map((op) => ({
                  value: op,
                  label: t(`ai.operationLabel.${op}`),
                }))}
              />
            </Form.Item>
            <Form.Item name="version" label={t("ai.version")} hidden>
              <Input />
            </Form.Item>
            <Form.Item name="tenant_id" label={t("ai.tenantId")}>
              <Input />
            </Form.Item>
          </AiSection>

          <AiSection title={t("ai.sectionTargets")} description={t("ai.sectionTargetsHint")}>
            <Space orientation="vertical" style={{ width: "100%" }}>
              {targets.map((target, index) => (
                <div
                  key={`${target.deployment_id}-${index}`}
                  className="fa-ai-target-editor"
                >
                  <Select
                    value={target.deployment_id || undefined}
                    placeholder={t("ai.deployment")}
                    options={(modelsQuery.data ?? []).map((model) => ({
                      value: model.id,
                      label: `${model.alias} (${model.id})`,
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
                    aria-label={t("ai.moveTargetUp")}
                    icon={<ArrowUpOutlined />}
                    disabled={index === 0}
                    onClick={() => setTargets((prev) => moveTarget(prev, index, -1))}
                  />
                  <Button
                    aria-label={t("ai.moveTargetDown")}
                    icon={<ArrowDownOutlined />}
                    disabled={index === targets.length - 1}
                    onClick={() => setTargets((prev) => moveTarget(prev, index, 1))}
                  />
                  <Button
                    aria-label={t("ai.deleteTarget")}
                    danger
                    icon={<DeleteOutlined />}
                    onClick={() =>
                      setTargets((prev) => prev.filter((_, targetIndex) => targetIndex !== index))
                    }
                  />
                </div>
              ))}
              <Button
                icon={<PlusOutlined />}
                onClick={() =>
                  setTargets((prev) => [
                    ...prev,
                    { deployment_id: "", enabled: true },
                  ])
                }
              >
                {t("ai.addTarget")}
              </Button>
            </Space>
          </AiSection>

          <AiSection title={t("ai.sectionBindings")} description={t("ai.sectionBindingsHint")}>
            <Form.Item name="prompt_key" label={t("ai.promptBinding")}>
              <Input />
            </Form.Item>
            <Form.Item name="admission" label={t("ai.admissionPolicy")}>
              <Input />
            </Form.Item>
            <Form.Item name="budget_id" label={t("ai.budgetId")}>
              <Input data-testid="budget-id" placeholder={t("ai.budgetIdHint")} />
            </Form.Item>
            <Form.Item name="budget_micros" label={t("ai.budgetMicros")}>
              <Input data-testid="budget-micros" inputMode="numeric" />
            </Form.Item>
            <Select
              allowClear
              style={{ width: "100%" }}
              placeholder={t("ai.selectExistingBudget")}
              options={(budgetsQuery.data ?? []).map((budget) => ({
                value: budget.id,
                label: `${budget.id} (${budget.budget_micros})`,
              }))}
              onChange={(id) => {
                const row = budgetsQuery.data?.find((budget) => budget.id === id);
                if (row) {
                  form.setFieldsValue({
                    budget_id: row.id,
                    budget_micros: row.budget_micros,
                  });
                }
              }}
            />
          </AiSection>
        </Form>
      </Drawer>
    </AdminPage>
  );
}
