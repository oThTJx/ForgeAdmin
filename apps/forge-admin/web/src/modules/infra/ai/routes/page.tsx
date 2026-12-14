import {
  ArrowDownOutlined,
  ArrowUpOutlined,
  BranchesOutlined,
  DeleteOutlined,
  EditOutlined,
  EyeOutlined,
  PlusOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { getAdminTenantContext } from "@/core/auth/tenant-context";
import {
  effectiveTenantForRequest,
  useTenantUiPolicy,
} from "@/core/auth/tenant-mode";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { TenantSelect } from "@/ui/TenantSelect";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Col,
  Drawer,
  Form,
  Input,
  InputNumber,
  Popconfirm,
  Row,
  Select,
  Space,
  Switch,
  Table,
  Tag,
  Typography,
} from "antd";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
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
import { AiParamEditor } from "../AiParamEditor";
import { aiAdminApi } from "../api";
import { formatUsdFromMicros } from "../money";
import {
  decodeParamForm,
  encodeParamForm,
  type AiParamFormValues,
} from "../params";
import { SUPPORTED_OPERATIONS } from "../presets";
import { invalidateAiOverview, invalidateAiRoutes } from "../query";
import { RouteResolvePreview } from "../RouteResolvePreview";
import {
  deploymentsForOperation,
  moveTarget,
  nextRouteKey,
  parseRouteKey,
  pruneTargetsForOperation,
  validateRouteTargets,
  type RouteTargetDraft,
} from "../routeKey";
import type {
  AiBudgetPolicy,
  AiPromptRecord,
  AiRateLimitPolicy,
  AiRouteDefinition,
  AiRouteRequirements,
} from "../types";

type RouteForm = {
  display_name: string;
  key?: string;
  operation: string;
  version: number;
  tenant_id?: string;
  admission?: string;
  prompt_key?: string;
  budget_policy_id?: string | null;
  req_tools?: boolean;
  req_json_schema?: boolean;
  req_streaming?: boolean;
  req_vision?: boolean;
  req_allow_contract_first?: boolean;
  req_min_context_window?: number | null;
  req_embedding_dimensions?: number | null;
} & AiParamFormValues;

function requirementsFromForm(values: RouteForm): AiRouteRequirements | undefined {
  const out: AiRouteRequirements = {};
  if (values.req_tools) out.tools = true;
  if (values.req_json_schema) out.json_schema = true;
  if (values.req_streaming) out.streaming = true;
  if (values.req_vision) out.vision = true;
  if (values.req_allow_contract_first) out.allow_contract_first = true;
  if (values.req_min_context_window != null) {
    out.min_context_window = Number(values.req_min_context_window);
  }
  if (values.req_embedding_dimensions != null) {
    out.embedding_dimensions = Number(values.req_embedding_dimensions);
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

function requirementFormValues(
  requirements?: AiRouteRequirements | null,
): Pick<
  RouteForm,
  | "req_tools"
  | "req_json_schema"
  | "req_streaming"
  | "req_vision"
  | "req_allow_contract_first"
  | "req_min_context_window"
  | "req_embedding_dimensions"
> {
  return {
    req_tools: Boolean(requirements?.tools),
    req_json_schema: Boolean(requirements?.json_schema),
    req_streaming: Boolean(requirements?.streaming),
    req_vision: Boolean(requirements?.vision),
    req_allow_contract_first: Boolean(requirements?.allow_contract_first),
    req_min_context_window: requirements?.min_context_window ?? undefined,
    req_embedding_dimensions: requirements?.embedding_dimensions ?? undefined,
  };
}

export default function RoutesPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const tenantUi = useTenantUiPolicy();
  const [form] = Form.useForm<RouteForm>();
  const [open, setOpen] = useState(false);
  const [targets, setTargets] = useState<RouteTargetDraft[]>([]);
  const [editing, setEditing] = useState<AiRouteDefinition | null>(null);
  const [previewRoute, setPreviewRoute] = useState<AiRouteDefinition | null>(null);

  const routesQuery = useQuery({
    queryKey: adminQueryKeys.ai.routes(),
    queryFn: async () => {
      const res = await aiAdminApi.listRoutes();
      return res.items;
    },
    ...queryPolicy.page,
  });

  const modelsQuery = useQuery({
    queryKey: adminQueryKeys.ai.models(),
    queryFn: async () => {
      const res = await aiAdminApi.listModels();
      return res.items;
    },
    ...queryPolicy.reference,
  });

  const budgetsQuery = useQuery({
    queryKey: adminQueryKeys.ai.budgetPolicies(),
    queryFn: async () => {
      const res = await aiAdminApi.listBudgetPolicies();
      return res.items as AiBudgetPolicy[];
    },
    ...queryPolicy.reference,
  });

  const promptsQuery = useQuery({
    queryKey: adminQueryKeys.ai.prompts(),
    queryFn: async () => {
      const res = await aiAdminApi.listPrompts();
      return res.items as AiPromptRecord[];
    },
    ...queryPolicy.reference,
  });

  const rateLimitsQuery = useQuery({
    queryKey: adminQueryKeys.ai.rateLimitPolicies(),
    queryFn: async () => {
      const res = await aiAdminApi.listRateLimitPolicies();
      return res.items as AiRateLimitPolicy[];
    },
    ...queryPolicy.reference,
  });

  const watchedOperation = Form.useWatch("operation", form);
  const watchedBudgetPolicyId = Form.useWatch("budget_policy_id", form);
  const routeOperation = watchedOperation || editing?.operation || "chat";
  const models = useMemo(() => modelsQuery.data ?? [], [modelsQuery.data]);
  const eligibleDeployments = useMemo(
    () =>
      deploymentsForOperation(
        models,
        routeOperation,
        targets.map((target) => target.deployment_id),
      ),
    [models, routeOperation, targets],
  );

  const budgets = budgetsQuery.data ?? [];
  const watchedTenantId = Form.useWatch("tenant_id", form);
  const watchedDisplayName = Form.useWatch("display_name", form);
  const selectedTenant = effectiveTenantForRequest(tenantUi, watchedTenantId);
  const selectedTenantKeys = useMemo(
    () =>
      new Set(
        (routesQuery.data ?? [])
          .filter((route) => (route.tenant_id ?? undefined) === selectedTenant)
          .map((route) => route.key),
      ),
    [routesQuery.data, selectedTenant],
  );
  const routeKeyPreview =
    editing?.key ??
    (watchedDisplayName
      ? nextRouteKey(watchedDisplayName, selectedTenantKeys)
      : undefined);
  const compatibleBudgets = budgets.filter((budget) => {
    const tenantMatches = selectedTenant
      ? !budget.tenant_id || budget.tenant_id === selectedTenant
      : !budget.tenant_id;
    const routeMatches =
      !budget.route || budget.route === (routeKeyPreview ?? editing?.key);
    return tenantMatches && routeMatches;
  });
  const promptOptions = (promptsQuery.data ?? []).filter(
    (prompt) =>
      Boolean(prompt.active_version) || prompt.key === editing?.prompt_binding?.prompt_key,
  );

  const saveMutation = useMutation({
    mutationFn: async (values: RouteForm) => {
      const displayName = values.display_name.trim();
      if (!displayName) {
        throw new Error(t("ai.routeDisplayNameRequired"));
      }
      const tenantId =
        effectiveTenantForRequest(tenantUi, values.tenant_id) ?? null;
      const tenantKeys = new Set(
        (routesQuery.data ?? [])
          .filter((route) => (route.tenant_id ?? undefined) === (tenantId ?? undefined))
          .map((route) => route.key),
      );
      const rawKey = editing
        ? editing.key
        : nextRouteKey(displayName, tenantKeys);
      const parsed = parseRouteKey(rawKey);
      if (!parsed.ok) {
        throw new Error(t(`ai.routeKeyError.${parsed.code}`));
      }
      const targetCheck = validateRouteTargets(targets);
      if (!targetCheck.ok) {
        throw new Error(t(`ai.routeTargetError.${targetCheck.reason}`));
      }
      let params;
      try {
        params = encodeParamForm(values);
      } catch (err) {
        throw new Error(
          t(`ai.paramExtraError.${(err as Error).message}`, {
            defaultValue: (err as Error).message,
          }),
        );
      }
      const budgetPolicyId = values.budget_policy_id?.trim() || null;
      const requirements = requirementsFromForm(values);
      const body: AiRouteDefinition = {
        key: parsed.key,
        display_name: displayName,
        operation: values.operation,
        targets,
        version: values.version || 1,
        tenant_id: tenantId,
        admission: values.admission || null,
        budget_policy_id: budgetPolicyId,
        prompt_binding: values.prompt_key
          ? { prompt_key: values.prompt_key }
          : null,
        ...(requirements ? { requirements } : {}),
        ...(params ? { params } : {}),
      };
      await aiAdminApi.upsertRoute(body, editing?.version);
      return body;
    },
    onSuccess: async () => {
      message.success(t("common.saved"));
      setOpen(false);
      setEditing(null);
      form.resetFields();
      await Promise.all([
        invalidateAiRoutes(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const deleteMutation = useMutation({
    mutationFn: (row: AiRouteDefinition) =>
      aiAdminApi.deleteRoute(row.key, row.tenant_id ?? null),
    onSuccess: async () => {
      message.success(t("common.deleted"));
      await Promise.all([
        invalidateAiRoutes(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const openCreate = () => {
    setEditing(null);
    setTargets([]);
    form.setFieldsValue({
      display_name: "",
      operation: "chat",
      version: 1,
      tenant_id: tenantUi.showTenantControls
        ? getAdminTenantContext()
        : undefined,
      budget_policy_id: undefined,
      ...requirementFormValues(null),
      ...decodeParamForm(null),
    });
    setOpen(true);
  };

  const openEdit = (row: AiRouteDefinition) => {
    setEditing(row);
    setTargets(
      row.targets.map((target) => ({
        deployment_id: target.deployment_id,
        enabled: target.enabled,
        param_overrides: target.param_overrides,
      })),
    );
    form.setFieldsValue({
      display_name: row.display_name,
      key: row.key,
      operation: row.operation,
      version: row.version,
      tenant_id: row.tenant_id ?? undefined,
      admission: row.admission ?? undefined,
      prompt_key: row.prompt_binding?.prompt_key,
      budget_policy_id: row.budget_policy_id ?? undefined,
      ...requirementFormValues(row.requirements),
      ...decodeParamForm(row.params),
    });
    setOpen(true);
  };

  const rows = routesQuery.data ?? [];
  const modelName = (id: string) =>
    modelsQuery.data?.find((model) => model.id === id)?.alias ?? id;
  const budgetLabel = (id: string | null | undefined) => {
    if (!id) return null;
    const policy = budgets.find((budget) => budget.id === id);
    if (!policy) return id;
    return `${policy.id} · ${formatUsdFromMicros(policy.limit_micros)}`;
  };
  const boundCount = rows.filter((row) => row.targets.length > 0).length;
  const budgetedCount = rows.filter((row) => Boolean(row.budget_policy_id)).length;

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
            {t("common.refresh")}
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
            rowKey={(row) => `${row.key}:${row.tenant_id ?? ""}`}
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
                title: t("ai.displayName"),
                dataIndex: "display_name",
                onCell: responsiveTableCell(t("ai.displayName")),
                render: (_: string, row: AiRouteDefinition) => (
                  <AiEntityIdentity
                    title={row.display_name}
                    subtitle={<AiCodeValue>{row.key}</AiCodeValue>}
                    meta={
                      <>
                        <AiOperationTag operation={row.operation} />
                        {tenantUi.mode === "required" && row.tenant_id ? (
                          <Tag>{row.tenant_id}</Tag>
                        ) : null}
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
                    {row.budget_policy_id ? (
                      <Tag>{row.budget_policy_id}</Tag>
                    ) : null}
                  </Space>
                ),
              },
              {
                title: t("common.operations"),
                key: "actions",
                onCell: responsiveTableCell(t("common.operations")),
                render: (_: unknown, row: AiRouteDefinition) => {
                  const readOnlyGlobal =
                    tenantUi.mode === "required" &&
                    !tenantUi.isPlatformAdmin &&
                    !row.tenant_id;
                  return (
                    <Space>
                      <Button
                        type="link"
                        size="small"
                        icon={<EyeOutlined aria-hidden />}
                        onClick={() => setPreviewRoute(row)}
                      >
                        {t("ai.previewRoute")}
                      </Button>
                      <Button
                        type="link"
                        size="small"
                        icon={<EditOutlined aria-hidden />}
                        disabled={readOnlyGlobal}
                        onClick={() => openEdit(row)}
                      >
                        {t("common.edit")}
                      </Button>
                      <Popconfirm
                        title={t("ai.deleteRouteConfirm")}
                        okText={t("common.delete")}
                        cancelText={t("common.cancel")}
                        onConfirm={() => deleteMutation.mutate(row)}
                        disabled={readOnlyGlobal}
                      >
                        <Button
                          type="link"
                          size="small"
                          danger
                          icon={<DeleteOutlined aria-hidden />}
                          disabled={readOnlyGlobal}
                          loading={
                            deleteMutation.isPending &&
                            deleteMutation.variables?.key === row.key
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
        </AiDataSurface>
      </div>

      <Drawer
        title={t("ai.sectionPreview")}
        open={Boolean(previewRoute)}
        onClose={() => setPreviewRoute(null)}
        size={DIALOG_WIDTHS.formDrawerWide}
        forceRender
      >
        {previewRoute ? (
          <RouteResolvePreview
            routeKey={previewRoute.key}
            tenantId={previewRoute.tenant_id}
          />
        ) : null}
      </Drawer>

      <Drawer
        title={editing ? editing.display_name : t("ai.addRoute")}
        open={open}
        onClose={() => {
          setOpen(false);
          setEditing(null);
        }}
        size={DIALOG_WIDTHS.formDrawerWide}
        forceRender
        extra={
          <Button type="primary" loading={saveMutation.isPending} onClick={() => form.submit()}>
            {t("common.save")}
          </Button>
        }
      >
        <Form form={form} layout="vertical" onFinish={(values) => saveMutation.mutate(values)} requiredMark="optional">
          <AiSection title={t("ai.sectionIdentity")} description={t("ai.routeIdentityHint")}>
            <Form.Item
              name="display_name"
              label={t("ai.displayName")}
              extra={editing ? undefined : t("ai.routeDisplayNameHint")}
              rules={[{ required: true }]}
            >
              <Input
                data-testid="route-display-name"
                placeholder={t("ai.routeDisplayNamePlaceholder")}
              />
            </Form.Item>
            {editing ? (
              <Form.Item label={t("ai.routeKey")}>
                <span data-testid="route-key">
                  <AiCodeValue>{editing.key}</AiCodeValue>
                </span>
              </Form.Item>
            ) : null}
            <Form.Item
              name="operation"
              label={t("ai.operation")}
              rules={[{ required: true }]}
              extra={editing ? t("ai.routeOperationLockedHint") : undefined}
            >
              <Select
                disabled={Boolean(editing)}
                options={SUPPORTED_OPERATIONS.map((op) => ({
                  value: op,
                  label: t(`ai.operationLabel.${op}`),
                }))}
                onChange={(nextOperation: string) => {
                  setTargets((prev) =>
                    pruneTargetsForOperation(prev, models, nextOperation),
                  );
                  if (nextOperation !== "chat") {
                    form.setFieldValue("prompt_key", undefined);
                  }
                }}
              />
            </Form.Item>
            <Form.Item name="version" label={t("ai.version")} hidden>
              <Input />
            </Form.Item>
            {tenantUi.showTenantControls ? (
              <Form.Item name="tenant_id" label={t("ai.tenantId")}>
                <TenantSelect testId="route-tenant-id" />
              </Form.Item>
            ) : null}
          </AiSection>

          <AiSection title={t("ai.sectionTargets")} description={t("ai.sectionTargetsHint")}>
            <Space orientation="vertical" style={{ width: "100%" }}>
              {targets.map((target, index) => {
                const taken = new Set(
                  targets
                    .map((row, rowIndex) =>
                      rowIndex === index ? "" : row.deployment_id,
                    )
                    .filter(Boolean),
                );
                const options = eligibleDeployments
                  .filter(
                    (model) =>
                      !taken.has(model.id) || model.id === target.deployment_id,
                  )
                  .map((model) => ({
                    value: model.id,
                    label: `${model.alias || model.id} (${model.id})`,
                    disabled: model.enabled === false,
                  }));
                return (
                  <div
                    key={`${target.deployment_id}-${index}`}
                    className="fa-ai-target-editor"
                  >
                    <Select
                      showSearch
                      optionFilterProp="label"
                      value={target.deployment_id || undefined}
                      placeholder={t("ai.deployment")}
                      options={options}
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
                        setTargets((prev) =>
                          prev.filter((_, targetIndex) => targetIndex !== index),
                        )
                      }
                    />
                  </div>
                );
              })}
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

          {routeOperation === "chat" ||
          routeOperation === "translation" ||
          routeOperation === "embedding" ? (
            <AiSection
              title={t("ai.sectionRequirements")}
              description={t("ai.sectionRequirementsHint")}
            >
              <Row gutter={16}>
                {routeOperation === "chat" ? (
                  <>
                    <Col xs={12} sm={8}>
                      <Form.Item
                        name="req_tools"
                        label={t("ai.capTools")}
                        valuePropName="checked"
                      >
                        <Switch />
                      </Form.Item>
                    </Col>
                    <Col xs={12} sm={8}>
                      <Form.Item
                        name="req_json_schema"
                        label={t("ai.capJsonSchema")}
                        valuePropName="checked"
                      >
                        <Switch />
                      </Form.Item>
                    </Col>
                    <Col xs={12} sm={8}>
                      <Form.Item
                        name="req_streaming"
                        label={t("ai.capStreaming")}
                        valuePropName="checked"
                      >
                        <Switch />
                      </Form.Item>
                    </Col>
                    <Col xs={12} sm={8}>
                      <Form.Item
                        name="req_vision"
                        label={t("ai.capVision")}
                        valuePropName="checked"
                      >
                        <Switch />
                      </Form.Item>
                    </Col>
                    <Col xs={24} sm={8}>
                      <Form.Item
                        name="req_min_context_window"
                        label={t("ai.capContextWindow")}
                      >
                        <InputNumber
                          data-testid="route-min-context"
                          style={{ width: "100%" }}
                          min={0}
                          step={1000}
                        />
                      </Form.Item>
                    </Col>
                  </>
                ) : null}
                {routeOperation === "embedding" ? (
                  <Col xs={24} sm={8}>
                    <Form.Item
                      name="req_embedding_dimensions"
                      label={t("ai.capEmbeddingDimensions")}
                    >
                      <InputNumber
                        data-testid="route-embedding-dimensions"
                        style={{ width: "100%" }}
                        min={1}
                        step={1}
                      />
                    </Form.Item>
                  </Col>
                ) : null}
                <Col xs={12} sm={8}>
                  <Form.Item
                    name="req_allow_contract_first"
                    label={t("ai.allowContractFirst")}
                    valuePropName="checked"
                  >
                    <Switch />
                  </Form.Item>
                </Col>
              </Row>
            </AiSection>
          ) : null}

          <AiParamEditor operation={routeOperation} mode="overrides" />

          <AiSection title={t("ai.sectionBindings")} description={t("ai.sectionBindingsHint")}>
            {routeOperation === "chat" ? (
              <Form.Item name="prompt_key" label={t("ai.promptBinding")}>
                <Select
                  allowClear
                  showSearch
                  optionFilterProp="label"
                  data-testid="route-prompt"
                  placeholder={t("ai.promptBinding")}
                  options={promptOptions.map((prompt) => ({
                    value: prompt.key,
                    label: prompt.active_version
                      ? `${prompt.display_name} · ${prompt.key} (${prompt.active_version})`
                      : `${prompt.display_name} · ${prompt.key}`,
                  }))}
                />
              </Form.Item>
            ) : null}
            <Form.Item name="admission" label={t("ai.admissionPolicy")}>
              <Select
                allowClear
                showSearch
                optionFilterProp="label"
                data-testid="route-admission"
                placeholder={t("ai.admissionPolicy")}
                options={(rateLimitsQuery.data ?? []).map((policy) => ({
                  value: policy.id,
                  label: policy.id,
                }))}
              />
            </Form.Item>
            <Form.Item
              name="budget_policy_id"
              label={t("ai.budgetPolicy")}
              extra={t("ai.routeBudgetBindHint")}
            >
              <Select
                allowClear
                showSearch
                optionFilterProp="label"
                data-testid="route-budget-policy"
                placeholder={t("ai.selectExistingBudget")}
                options={compatibleBudgets.map((budget) => ({
                  value: budget.id,
                  label: `${budget.name} · ${formatUsdFromMicros(budget.limit_micros)}`,
                }))}
                popupRender={(menu) => (
                  <>
                    {menu}
                    <div className="fa-ai-select-footer">
                      <Button
                        type="link"
                        onClick={() => navigate("/system/infra/ai/budgets")}
                      >
                        {t("ai.manageBudgets")}
                      </Button>
                    </div>
                  </>
                )}
              />
            </Form.Item>
            {watchedBudgetPolicyId ? (
              <Typography.Text type="secondary">
                {budgetLabel(watchedBudgetPolicyId)}
              </Typography.Text>
            ) : null}
          </AiSection>
        </Form>
      </Drawer>
    </AdminPage>
  );
}
