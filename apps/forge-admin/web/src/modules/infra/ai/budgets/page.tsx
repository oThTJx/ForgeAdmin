import {
  DeleteOutlined,
  EditOutlined,
  PlusOutlined,
  ReloadOutlined,
  WalletOutlined,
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
  Drawer,
  Form,
  Input,
  InputNumber,
  Progress,
  Select,
  Space,
  Switch,
  Table,
  Tag,
  Typography,
} from "antd";
import dayjs from "dayjs";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import {
  AiCodeValue,
  AiDataSurface,
  AiEmptyState,
  AiEntityIdentity,
  AiPageToolbar,
  AiSection,
  AiWorkspaceSummary,
} from "../AiUi";
import { aiAdminApi } from "../api";
import { formatUsdFromMicros, microsToUsd, usdToMicros } from "../money";
import { invalidateAiBudgetPolicies, invalidateAiOverview } from "../query";
import type {
  AiBudgetAlert,
  AiBudgetPolicy,
  AiBudgetState,
  AiBudgetStatus,
  AiBudgetWindowName,
  AiRouteDefinition,
} from "../types";

type BudgetForm = {
  id: string;
  name: string;
  description?: string;
  tenant_id?: string;
  route?: string;
  budget_window: AiBudgetWindowName;
  budget_usd?: number | string | null;
  hard_stop: boolean;
  status: AiBudgetState;
  thresholds: number[];
};

const DEFAULT_THRESHOLDS = [50, 80, 100];

function thresholdLabel(bps: number): string {
  return `${(bps / 100).toFixed(bps % 100 === 0 ? 0 : 1)}%`;
}

export default function BudgetsPage() {
  const { t } = useTranslation();
  const { message, modal } = App.useApp();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const tenantUi = useTenantUiPolicy();
  const [form] = Form.useForm<BudgetForm>();
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<AiBudgetPolicy | null>(null);

  const budgetsQuery = useQuery({
    queryKey: adminQueryKeys.ai.budgetPolicies(),
    queryFn: async () => {
      const res = await aiAdminApi.listBudgetPolicies();
      return res.items;
    },
    ...queryPolicy.page,
  });

  const statusQuery = useQuery({
    queryKey: adminQueryKeys.ai.budgetStatus(),
    queryFn: async () => {
      const res = await aiAdminApi.listBudgetStatus();
      return res.items;
    },
    ...queryPolicy.page,
  });

  const alertsQuery = useQuery({
    queryKey: adminQueryKeys.ai.budgetAlerts(),
    queryFn: async () => {
      const res = await aiAdminApi.listBudgetAlerts();
      return res.items;
    },
    ...queryPolicy.page,
  });

  const routesQuery = useQuery({
    queryKey: adminQueryKeys.ai.routes(),
    queryFn: async () => {
      const res = await aiAdminApi.listRoutes();
      return res.items as AiRouteDefinition[];
    },
    ...queryPolicy.reference,
  });

  const rows = budgetsQuery.data ?? [];
  const statusRows = useMemo(
    () => statusQuery.data ?? [],
    [statusQuery.data],
  );
  const alerts = alertsQuery.data ?? [];
  const routes = useMemo(() => routesQuery.data ?? [], [routesQuery.data]);

  const statusById = useMemo(() => {
    const map = new Map<string, AiBudgetStatus>();
    for (const row of statusRows) map.set(row.policy_id, row);
    return map;
  }, [statusRows]);

  const routesByBudget = useMemo(() => {
    const map = new Map<string, AiRouteDefinition[]>();
    for (const route of routes) {
      const id = route.budget_policy_id?.trim();
      if (!id) continue;
      const list = map.get(id) ?? [];
      list.push(route);
      map.set(id, list);
    }
    return map;
  }, [routes]);

  const alerting = statusRows.filter(
    (row) => row.thresholds_crossed_bps.length > 0,
  );

  const refresh = async () => {
    await Promise.all([
      budgetsQuery.refetch(),
      statusQuery.refetch(),
      alertsQuery.refetch(),
    ]);
  };

  const saveMutation = useMutation({
    mutationFn: async (values: BudgetForm) => {
      const id = values.id?.trim();
      if (!id) throw new Error(t("ai.budgetIdRequired"));
      const limitMicros = usdToMicros(values.budget_usd);
      if (limitMicros == null || limitMicros <= 0) {
        throw new Error(t("ai.budgetAmountRequired"));
      }
      const thresholds = Array.from(
        new Set(
          (values.thresholds ?? [])
            .map((percent) => Math.round(Number(percent) * 100))
            .filter((bps) => Number.isFinite(bps) && bps >= 1 && bps <= 10_000),
        ),
      ).sort((left, right) => left - right);
      if (thresholds.length === 0) {
        throw new Error(t("ai.budgetThresholdRequired"));
      }
      const body: AiBudgetPolicy = {
        id,
        version: editing?.version ?? 1,
        name: values.name?.trim() || id,
        description: values.description?.trim() || null,
        tenant_id:
          effectiveTenantForRequest(tenantUi, values.tenant_id) ?? null,
        route: values.route?.trim() || null,
        budget_window: values.budget_window,
        limit_micros: limitMicros,
        hard_stop: values.hard_stop,
        alert_thresholds_bps: thresholds,
        status: values.status,
        expected_version: editing?.version,
      };
      await aiAdminApi.upsertBudgetPolicy(body);
      return body;
    },
    onSuccess: async () => {
      message.success(t("common.saved"));
      setOpen(false);
      setEditing(null);
      form.resetFields();
      await Promise.all([
        invalidateAiBudgetPolicies(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const deleteMutation = useMutation({
    mutationFn: (id: string) => aiAdminApi.deleteBudgetPolicy(id),
    onSuccess: async () => {
      message.success(t("common.deleted"));
      await Promise.all([
        invalidateAiBudgetPolicies(queryClient),
        invalidateAiOverview(queryClient),
      ]);
    },
    onError: (err: Error) => message.error(err.message),
  });

  const openCreate = () => {
    setEditing(null);
    form.setFieldsValue({
      id: "",
      name: "",
      description: "",
      tenant_id: tenantUi.showTenantControls
        ? getAdminTenantContext()
        : undefined,
      route: undefined,
      budget_window: "day",
      budget_usd: undefined,
      hard_stop: true,
      status: "active",
      thresholds: DEFAULT_THRESHOLDS,
    });
    setOpen(true);
  };

  const openEdit = (row: AiBudgetPolicy) => {
    setEditing(row);
    form.setFieldsValue({
      id: row.id,
      name: row.name,
      description: row.description ?? undefined,
      tenant_id: row.tenant_id ?? undefined,
      route: row.route ?? undefined,
      budget_window: row.budget_window,
      budget_usd: microsToUsd(row.limit_micros),
      hard_stop: row.hard_stop,
      status: row.status,
      thresholds: row.alert_thresholds_bps.map((bps) =>
        Math.round(bps / 100),
      ),
    });
    setOpen(true);
  };

  const confirmDelete = (row: AiBudgetPolicy) => {
    const bound = routesByBudget.get(row.id) ?? [];
    const status = statusById.get(row.id);
    const reserved = status?.reserved_micros ?? 0;
    modal.confirm({
      title: t("ai.budgetDeleteTitle"),
      content:
        bound.length > 0
          ? t("ai.budgetDeleteBoundBody", { count: bound.length })
          : reserved > 0
            ? t("ai.budgetDeleteReservedBody")
            : t("ai.budgetDeleteBody"),
      okType: "danger",
      onOk: () => deleteMutation.mutateAsync(row.id),
    });
  };

  const scopeText = (row: AiBudgetPolicy | AiBudgetStatus) => {
    if (row.route) {
      return `${t("ai.budgetRouteScope")}: ${row.route}`;
    }
    if (row.tenant_id) {
      return `${t("ai.tenantId")}: ${row.tenant_id}`;
    }
    return t("ai.budgetScopePlatform");
  };

  return (
    <AdminPage
      className="fa-ai-page"
      title={t("ai.budgetsTitle")}
      extra={
        <AiPageToolbar>
          <Button
            icon={<ReloadOutlined />}
            onClick={() => void refresh()}
            loading={
              budgetsQuery.isFetching ||
              statusQuery.isFetching ||
              alertsQuery.isFetching
            }
          >
            {t("common.refresh")}
          </Button>
          <Button type="primary" icon={<PlusOutlined />} onClick={openCreate}>
            {t("ai.addBudget")}
          </Button>
        </AiPageToolbar>
      }
    >
      <div className="fa-ai-workspace">
        <AiWorkspaceSummary
          icon={<WalletOutlined />}
          title={t("ai.budgetsTitle")}
          description={t("ai.budgetsHint")}
          metrics={[
            { label: t("ai.metric.budgets"), value: rows.length },
            { label: t("ai.metric.budgetAlerts"), value: alerting.length },
            {
              label: t("ai.metric.boundRoutes"),
              value: routes.filter((route) => Boolean(route.budget_policy_id))
                .length,
            },
            { label: t("ai.metric.budgetEvents"), value: alerts.length },
          ]}
        />

        <AiDataSurface>
          <Table
            className="fa-responsive-table"
            rowKey="id"
            loading={budgetsQuery.isFetching || statusQuery.isFetching}
            dataSource={rows}
            pagination={false}
            locale={{
              emptyText: (
                <AiEmptyState
                  title={t("ai.emptyBudgetsTitle")}
                  description={t("ai.emptyBudgetsBody")}
                  action={
                    <Button type="primary" onClick={openCreate}>
                      {t("ai.addBudget")}
                    </Button>
                  }
                />
              ),
            }}
            columns={[
              {
                title: t("ai.budgetPolicy"),
                dataIndex: "id",
                onCell: responsiveTableCell(t("ai.budgetPolicy")),
                render: (_: string, row: AiBudgetPolicy) => (
                  <AiEntityIdentity
                    title={
                      <Space size={6} wrap>
                        <strong>{row.name}</strong>
                        <AiCodeValue>{row.id}</AiCodeValue>
                        {row.status === "disabled" ? (
                          <Tag>{t("ai.budgetStatusDisabled")}</Tag>
                        ) : null}
                      </Space>
                    }
                    subtitle={
                      <Typography.Text type="secondary">
                        {scopeText(row)}
                        {row.description ? ` · ${row.description}` : ""}
                      </Typography.Text>
                    }
                  />
                ),
              },
              {
                title: t("ai.budgetWindow"),
                key: "window",
                onCell: responsiveTableCell(t("ai.budgetWindow")),
                render: (_: unknown, row: AiBudgetPolicy) => (
                  <Tag color={row.budget_window === "day" ? "blue" : "purple"}>
                    {row.budget_window === "day"
                      ? t("ai.budgetWindowDay")
                      : t("ai.budgetWindowMonth")}
                  </Tag>
                ),
              },
              {
                title: t("ai.budgetCeiling"),
                key: "limit",
                onCell: responsiveTableCell(t("ai.budgetCeiling")),
                render: (_: unknown, row: AiBudgetPolicy) => (
                  <div>
                    <div>{formatUsdFromMicros(row.limit_micros)}</div>
                    <Tag color={row.hard_stop ? "red" : "default"}>
                      {row.hard_stop
                        ? t("ai.budgetHardStopBadge")
                        : t("ai.budgetSoftStopBadge")}
                    </Tag>
                  </div>
                ),
              },
              {
                title: t("ai.budgetBurn"),
                key: "burn",
                onCell: responsiveTableCell(t("ai.budgetBurn")),
                render: (_: unknown, row: AiBudgetPolicy) => {
                  const status = statusById.get(row.id);
                  if (!status) {
                    return (
                      <Typography.Text type="secondary">
                        {t("ai.budgetNoUsage")}
                      </Typography.Text>
                    );
                  }
                  const pct = Math.min(100, status.used_bps / 100);
                  return (
                    <div className="fa-ai-budget-burn">
                      <Progress
                        percent={pct}
                        size="small"
                        status={
                          status.thresholds_crossed_bps.length > 0
                            ? "exception"
                            : "normal"
                        }
                        format={() => `${pct.toFixed(0)}%`}
                      />
                      <Typography.Text type="secondary">
                        {t("ai.budgetSpent")}{" "}
                        {formatUsdFromMicros(status.spent_micros)}
                        {" · "}
                        {t("ai.budgetReserved")}{" "}
                        {formatUsdFromMicros(status.reserved_micros)}
                        {" · "}
                        {t("ai.budgetRemaining")}{" "}
                        {formatUsdFromMicros(status.remaining_micros)}
                      </Typography.Text>
                    </div>
                  );
                },
              },
              {
                title: t("ai.budgetProjection"),
                key: "projection",
                onCell: responsiveTableCell(t("ai.budgetProjection")),
                render: (_: unknown, row: AiBudgetPolicy) => {
                  const status = statusById.get(row.id);
                  if (!status?.projected_micros) {
                    return (
                      <Typography.Text type="secondary">-</Typography.Text>
                    );
                  }
                  return (
                    <div>
                      <div>{formatUsdFromMicros(status.projected_micros)}</div>
                      <Typography.Text type="secondary">
                        {t("ai.budgetBurnRate", {
                          rate: formatUsdFromMicros(
                            status.burn_rate_micros_per_hour ?? 0,
                          ),
                        })}
                      </Typography.Text>
                    </div>
                  );
                },
              },
              {
                title: t("ai.budgetThresholds"),
                key: "thresholds",
                onCell: responsiveTableCell(t("ai.budgetThresholds")),
                render: (_: unknown, row: AiBudgetPolicy) => {
                  const status = statusById.get(row.id);
                  return (
                    <Space size={4} wrap>
                      {row.alert_thresholds_bps.map((bps) => {
                        const hit = status
                          ? status.thresholds_crossed_bps.includes(bps)
                          : false;
                        return (
                          <Tag key={bps} color={hit ? "red" : "default"}>
                            {thresholdLabel(bps)}
                          </Tag>
                        );
                      })}
                    </Space>
                  );
                },
              },
              {
                title: t("ai.budgetBoundRoutes"),
                key: "routes",
                onCell: responsiveTableCell(t("ai.budgetBoundRoutes")),
                render: (_: unknown, row: AiBudgetPolicy) => {
                  const bound = routesByBudget.get(row.id) ?? [];
                  if (bound.length === 0) {
                    return row.route ? (
                      <Tag>{t("ai.budgetScopeAutoApplied")}</Tag>
                    ) : (
                      <Button
                        type="link"
                        size="small"
                        onClick={() => navigate("/system/infra/ai/routes")}
                      >
                        {t("ai.budgetBindOnRoutes")}
                      </Button>
                    );
                  }
                  return (
                    <Space wrap size={4}>
                      {bound.slice(0, 3).map((route) => (
                        <Tag key={route.key}>
                          {route.display_name || route.key}
                        </Tag>
                      ))}
                      {bound.length > 3 ? (
                        <Typography.Text type="secondary">
                          +{bound.length - 3}
                        </Typography.Text>
                      ) : null}
                    </Space>
                  );
                },
              },
              {
                title: t("common.operations"),
                key: "actions",
                onCell: responsiveTableCell(t("common.operations")),
                render: (_: unknown, row: AiBudgetPolicy) => {
                  const readOnlyGlobal =
                    tenantUi.mode === "required" &&
                    !tenantUi.isPlatformAdmin &&
                    !row.tenant_id;
                  return (
                    <Space>
                      <Button
                        type="link"
                        size="small"
                        icon={<EditOutlined aria-hidden />}
                        disabled={readOnlyGlobal}
                        onClick={() => openEdit(row)}
                      >
                        {t("common.edit")}
                      </Button>
                      <Button
                        type="link"
                        size="small"
                        danger
                        icon={<DeleteOutlined aria-hidden />}
                        disabled={readOnlyGlobal}
                        onClick={() => confirmDelete(row)}
                      >
                        {t("common.delete")}
                      </Button>
                    </Space>
                  );
                },
              },
            ]}
          />
        </AiDataSurface>

        <AiSection
          title={t("ai.budgetAlertsTitle")}
          description={t("ai.budgetAlertsHint")}
        >
          <AiDataSurface>
            <Table
              className="fa-responsive-table"
              rowKey={(row: AiBudgetAlert) =>
                `${row.policy_id}:${row.window_start_unix_ms}:${row.threshold_bps}`
              }
              dataSource={alerts}
              pagination={false}
              size="small"
              loading={alertsQuery.isFetching}
              locale={{
                emptyText: (
                  <AiEmptyState
                    title={t("ai.budgetAlertEmptyTitle")}
                    description={t("ai.budgetAlertEmptyBody")}
                  />
                ),
              }}
              columns={[
                {
                  title: t("ai.budgetAlertTime"),
                  key: "time",
                  onCell: responsiveTableCell(t("ai.budgetAlertTime")),
                  render: (_: unknown, row: AiBudgetAlert) =>
                    dayjs(row.created_at_unix_ms).format("YYYY-MM-DD HH:mm"),
                },
                {
                  title: t("ai.budgetAlertPolicy"),
                  key: "policy",
                  onCell: responsiveTableCell(t("ai.budgetAlertPolicy")),
                  render: (_: unknown, row: AiBudgetAlert) => (
                    <Space size={6} wrap>
                      <strong>{row.policy_name}</strong>
                      <AiCodeValue>{row.policy_id}</AiCodeValue>
                    </Space>
                  ),
                },
                {
                  title: t("ai.budgetAlertScope"),
                  key: "scope",
                  onCell: responsiveTableCell(t("ai.budgetAlertScope")),
                  render: (_: unknown, row: AiBudgetAlert) => {
                    if (row.route) return `${t("ai.budgetRouteScope")}: ${row.route}`;
                    if (row.tenant_id) return `${t("ai.tenantId")}: ${row.tenant_id}`;
                    return t("ai.budgetScopePlatform");
                  },
                },
                {
                  title: t("ai.budgetAlertThreshold"),
                  key: "threshold",
                  onCell: responsiveTableCell(t("ai.budgetAlertThreshold")),
                  render: (_: unknown, row: AiBudgetAlert) => (
                    <Tag color="red">{thresholdLabel(row.threshold_bps)}</Tag>
                  ),
                },
                {
                  title: t("ai.budgetAlertSpent"),
                  key: "spent",
                  onCell: responsiveTableCell(t("ai.budgetAlertSpent")),
                  render: (_: unknown, row: AiBudgetAlert) =>
                    formatUsdFromMicros(row.spent_micros),
                },
                {
                  title: t("ai.budgetAlertWindow"),
                  key: "window",
                  onCell: responsiveTableCell(t("ai.budgetAlertWindow")),
                  render: (_: unknown, row: AiBudgetAlert) =>
                    dayjs(row.window_start_unix_ms).format("YYYY-MM-DD HH:mm"),
                },
              ]}
            />
          </AiDataSurface>
        </AiSection>
      </div>

      <Drawer
        title={editing ? editing.name || editing.id : t("ai.addBudget")}
        open={open}
        onClose={() => {
          setOpen(false);
          setEditing(null);
        }}
        size={DIALOG_WIDTHS.formDrawer}
        forceRender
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
          <AiSection
            title={t("ai.budgetPurposeTitle")}
            description={t("ai.budgetPurposeBody")}
          >
            <Form.Item
              name="id"
              label={t("ai.budgetId")}
              extra={t("ai.budgetIdCreateHint")}
              rules={[{ required: true, message: t("ai.budgetIdRequired") }]}
            >
              <Input
                data-testid="budget-id"
                disabled={Boolean(editing)}
                placeholder="ops.monthly"
              />
            </Form.Item>
            <Form.Item
              name="name"
              label={t("ai.budgetName")}
              rules={[{ required: true, message: t("ai.budgetNameRequired") }]}
            >
              <Input data-testid="budget-name" placeholder={t("ai.budgetName")} />
            </Form.Item>
            <Form.Item name="description" label={t("ai.budgetDescription")}>
              <Input.TextArea data-testid="budget-description" rows={2} />
            </Form.Item>
            {tenantUi.showTenantControls ? (
              <Form.Item name="tenant_id" label={t("ai.tenantId")}>
                <TenantSelect testId="budget-tenant-id" />
              </Form.Item>
            ) : null}
            <Form.Item
              name="route"
              label={t("ai.budgetRouteScope")}
              extra={t("ai.budgetRouteScopeHint")}
            >
              <Select
                allowClear
                showSearch
                optionFilterProp="label"
                data-testid="budget-route"
                placeholder={t("ai.budgetScopeShared")}
                options={routes.map((route) => ({
                  value: route.key,
                  label: `${route.display_name} · ${route.key}`,
                }))}
              />
            </Form.Item>
            <Form.Item
              name="budget_window"
              label={t("ai.budgetWindow")}
              rules={[{ required: true }]}
            >
              <Select
                data-testid="budget-window"
                options={[
                  { value: "day", label: t("ai.budgetWindowDay") },
                  { value: "month", label: t("ai.budgetWindowMonth") },
                ]}
              />
            </Form.Item>
          </AiSection>

          <AiSection
            title={t("ai.budgetCeilingTitle")}
            description={t("ai.budgetCeilingHint")}
          >
            <Form.Item
              name="budget_usd"
              label={t("ai.budgetAmountUsd")}
              extra={t("ai.budgetAmountUsdHint")}
              rules={[{ required: true, message: t("ai.budgetAmountRequired") }]}
            >
              <InputNumber
                data-testid="budget-usd"
                style={{ width: "100%" }}
                min={0}
                step={0.01}
                addonBefore="$"
              />
            </Form.Item>
            <Form.Item
              name="hard_stop"
              label={t("ai.budgetHardStop")}
              valuePropName="checked"
              extra={t("ai.budgetHardStopHint")}
            >
              <Switch
                data-testid="budget-hard-stop"
                checkedChildren={t("ai.budgetHardStopBadge")}
                unCheckedChildren={t("ai.budgetSoftStopBadge")}
              />
            </Form.Item>
            <Form.Item name="status" label={t("ai.budgetStatus")}>
              <Select
                data-testid="budget-status"
                options={[
                  { value: "active", label: t("ai.budgetStatusActive") },
                  { value: "disabled", label: t("ai.budgetStatusDisabled") },
                ]}
              />
            </Form.Item>
          </AiSection>

          <AiSection
            title={t("ai.budgetThresholds")}
            description={t("ai.budgetThresholdsHint")}
          >
            <Form.List name="thresholds">
              {(fields, { add, remove }) => (
                <Space direction="vertical" style={{ width: "100%" }}>
                  {fields.map((field) => (
                    <Space key={field.key} align="baseline">
                      <Form.Item
                        name={field.name}
                        rules={[
                          {
                            required: true,
                            message: t("ai.budgetThresholdRequired"),
                          },
                        ]}
                        noStyle
                      >
                        <InputNumber
                          data-testid="budget-threshold"
                          min={1}
                          max={100}
                          step={1}
                          addonAfter="%"
                        />
                      </Form.Item>
                      <Button
                        type="text"
                        danger
                        icon={<DeleteOutlined aria-hidden />}
                        onClick={() => remove(field.name)}
                      />
                    </Space>
                  ))}
                  <Button
                    block
                    icon={<PlusOutlined />}
                    onClick={() => add(90)}
                  >
                    {t("ai.budgetThresholdAdd")}
                  </Button>
                </Space>
              )}
            </Form.List>
          </AiSection>
        </Form>
      </Drawer>
    </AdminPage>
  );
}
