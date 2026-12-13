import {
  ArrowRightOutlined,
  BarChartOutlined,
  CloudServerOutlined,
  FileTextOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { useQueryErrorNotice } from "@/runtime/use-query-error-notice";
import { useQuery } from "@tanstack/react-query";
import {
  App,
  Button,
  Card,
  Col,
  Flex,
  Listy,
  Progress,
  Row,
  Space,
  Statistic,
  Typography,
} from "antd";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { AiSection, AiStatusTag } from "../AiUi";
import { aiAdminApi } from "../api";
import { formatCostMicros, formatTokenCount } from "../presentation";
import {
  isConfiguredOverview,
  type AiEffectiveRouteRow,
  type AiOverview,
} from "../types";

const RECENT_LIMIT = 10;

function sortEffectiveRows(rows: AiEffectiveRouteRow[]): AiEffectiveRouteRow[] {
  return [...rows].sort((a, b) => {
    if (a.status !== b.status) return a.status === "blocked" ? -1 : 1;
    return a.route.localeCompare(b.route);
  });
}

function formatInvocationTime(value: string): string {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return date.toLocaleString(undefined, {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

function configuredTargetsText(
  row: AiEffectiveRouteRow,
  t: TFunction,
): string | null {
  if (row.configured_targets.length === 0) return null;
  const enabled = row.configured_targets.filter(
    (target) => target.target_enabled && target.deployment_enabled,
  ).length;
  const reason = row.configured_targets.find((target) => target.excluded_reason)?.excluded_reason;
  const summary = t("ai.overviewEffectiveTargets", {
    enabled,
    total: row.configured_targets.length,
  });
  return reason ? `${summary} · ${reason}` : summary;
}

export default function OverviewPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const navigate = useNavigate();
  const overviewQuery = useQuery({
    queryKey: adminQueryKeys.ai.overview(),
    queryFn: () => aiAdminApi.overview(),
    ...queryPolicy.page,
  });
  const recentFilter = { page: 1, pageSize: RECENT_LIMIT };
  const recentQuery = useQuery({
    queryKey: adminQueryKeys.ai.invocations(recentFilter),
    queryFn: async () => {
      const response = await aiAdminApi.listInvocations(recentFilter);
      return response.items;
    },
    ...queryPolicy.page,
    retry: false,
  });
  useQueryErrorNotice(overviewQuery.error, message.error);

  const overview: AiOverview | null = overviewQuery.data ?? null;
  const configured = isConfiguredOverview(overview);
  const blockedCount = overview?.effective_blocked ?? 0;
  const readyCount = overview?.effective_ready ?? 0;
  const effectiveRows = sortEffectiveRows(overview?.effective_routes ?? []);
  const windows = overview?.cost_windows;
  const budgetWindows = overview?.budget_windows;
  const budgetAlerts = budgetWindows?.filter((row) => row.alert_hit) ?? [];
  const recentRows = recentQuery.data ?? [];
  const recentDenied = recentQuery.isError;

  const pipeline = [
    {
      key: "connections",
      title: t("ai.overviewStepConnections"),
      count: overview?.connections ?? 0,
      path: "/system/infra/ai/connections",
      cta: t("ai.addConnection"),
    },
    {
      key: "models",
      title: t("ai.overviewStepModels"),
      count: overview?.deployments ?? 0,
      path: "/system/infra/ai/models",
      cta: t("ai.addModel"),
    },
    {
      key: "routes",
      title: t("ai.overviewStepRoutes"),
      count: overview?.routes ?? 0,
      path: "/system/infra/ai/routes",
      cta: t("ai.addRoute"),
    },
    {
      key: "prompts",
      title: t("ai.overviewStepPrompts"),
      count: overview?.prompts ?? 0,
      path: "/system/infra/ai/prompts",
      cta: t("ai.addPrompt"),
    },
  ] as const;
  const nextStep =
    pipeline.filter((step) => step.key !== "prompts").find((step) => step.count === 0) ?? null;

  const primaryPath = !configured
    ? (nextStep?.path ?? "/system/infra/ai/connections")
    : blockedCount > 0
      ? "/system/infra/ai/routes"
      : "/system/infra/ai/usage";
  const primaryLabel = !configured
    ? (nextStep?.cta ?? t("ai.addConnection"))
    : blockedCount > 0
      ? t("ai.overviewEffectiveOpenRoutes")
      : t("ai.overviewUsageLink");

  const costTiles = windows
    ? [
        { key: "today", label: t("ai.overviewCostToday"), window: windows.today },
        { key: "d7", label: t("ai.overviewCostD7"), window: windows.d7 },
        { key: "d30", label: t("ai.overviewCostD30"), window: windows.d30 },
        { key: "mtd", label: t("ai.overviewCostMtd"), window: windows.mtd },
      ]
    : [];

  return (
    <AdminPage
      className="fa-ai-page"
      title={t("ai.overviewTitle")}
      extra={
        <Button
          icon={<ReloadOutlined />}
          onClick={() => {
            void overviewQuery.refetch();
            void recentQuery.refetch();
          }}
          loading={overviewQuery.isFetching || recentQuery.isFetching}
        >
          {t("ai.refresh")}
        </Button>
      }
    >
      <div className="fa-ai-workspace">
        <Card data-testid="ai-overview-status" aria-busy={overviewQuery.isLoading}>
          <Flex justify="space-between" align="flex-start" gap="large" wrap>
            <Space orientation="vertical" size="small" style={{ maxWidth: 720 }}>
              <Space wrap>
                <AiStatusTag
                  status={
                    !configured
                      ? "config"
                      : blockedCount > 0
                        ? "needsConformance"
                        : "ready"
                  }
                  text={
                    !configured
                      ? t("ai.unconfiguredTitle")
                      : blockedCount > 0
                        ? t("ai.overviewEffectiveBlocked", { count: blockedCount })
                        : t("ai.configuredTitle")
                  }
                />
                {configured ? (
                  <Typography.Text type="secondary" data-testid="ai-overview-effective-count">
                    {t("ai.overviewEffectiveReady", { count: readyCount })}
                    {" · "}
                    {t("ai.overviewEffectiveBlocked", { count: blockedCount })}
                  </Typography.Text>
                ) : (
                  <Typography.Text type="secondary">
                    {t("ai.configuredBody", {
                      version: overview?.control_plane_version ?? 0,
                    })}
                  </Typography.Text>
                )}
              </Space>
              <Typography.Title level={3} style={{ margin: 0 }}>
                {!configured ? t("ai.overviewStartTitle") : t("ai.overviewOpsTitle")}
              </Typography.Title>
              <Typography.Paragraph type="secondary" style={{ margin: 0 }}>
                {!configured
                  ? nextStep
                    ? t("ai.overviewNextStepBody", { step: nextStep.title })
                    : t("ai.overviewStartBody")
                  : blockedCount > 0
                    ? t("ai.overviewReadyBodyBlocked", { count: blockedCount })
                    : t("ai.overviewOpsBody")}
              </Typography.Paragraph>
            </Space>
            <Space wrap>
              <Button
                type="primary"
                icon={
                  !configured || blockedCount > 0 ? (
                    <CloudServerOutlined />
                  ) : (
                    <BarChartOutlined />
                  )
                }
                data-testid="ai-overview-primary-cta"
                onClick={() => navigate(primaryPath)}
              >
                {primaryLabel}
              </Button>
              <Button
                icon={<FileTextOutlined />}
                onClick={() => navigate("/system/infra/ai/invocations")}
              >
                {t("ai.overviewInvocationsLink")}
              </Button>
            </Space>
          </Flex>
        </Card>

        {!configured ? (
          <AiSection
            title={t("ai.overviewChainTitle")}
            description={t("ai.overviewChainHint")}
          >
            <Row gutter={[12, 12]} data-testid="ai-overview-chain">
              {pipeline.map((step) => (
                <Col key={step.key} xs={24} sm={12} xl={6}>
                  <Card size="small" hoverable onClick={() => navigate(step.path)}>
                    <Flex justify="space-between" align="center" gap="small">
                      <Space orientation="vertical" size={0}>
                        <Typography.Text strong>{step.title}</Typography.Text>
                        <Typography.Text type="secondary">
                          {step.count > 0
                            ? t("ai.overviewConfigured")
                            : t("ai.overviewPending")}
                        </Typography.Text>
                      </Space>
                      <Space>
                        <Typography.Title level={4} style={{ margin: 0 }}>
                          {step.count}
                        </Typography.Title>
                        <ArrowRightOutlined />
                      </Space>
                    </Flex>
                  </Card>
                </Col>
              ))}
            </Row>
          </AiSection>
        ) : (
          <>
            {windows ? (
              <AiSection
                title={t("ai.overviewCostTitle")}
                extra={
                  <Button type="link" onClick={() => navigate("/system/infra/ai/usage")}>
                    {t("ai.overviewUsageLink")}
                  </Button>
                }
              >
                <div data-testid="ai-overview-cost">
                  <Row gutter={[12, 12]}>
                    {costTiles.map((tile) => (
                      <Col key={tile.key} xs={12} xl={6}>
                        <Card size="small" hoverable onClick={() => navigate("/system/infra/ai/usage")}>
                          <Statistic
                            title={tile.label}
                            value={formatCostMicros(tile.window.cost_micros)}
                          />
                          <Typography.Text type="secondary">
                            {t("ai.overviewCostCallsErr", {
                              calls: tile.window.invocations,
                              errors: tile.window.errors,
                            })}
                          </Typography.Text>
                        </Card>
                      </Col>
                    ))}
                  </Row>
                </div>
              </AiSection>
            ) : null}

            {windows ? (
              <AiSection title={t("ai.overviewD7Summary")}>
                <div data-testid="ai-overview-ops-strip">
                  <Row gutter={[12, 12]}>
                    <Col xs={12} xl={6}>
                      <Statistic
                        title={t("ai.overviewD7Summary")}
                        value={formatCostMicros(windows.d7.cost_micros)}
                      />
                      <Typography.Text type="secondary">
                        {t("ai.overviewErrorRate", {
                          pct: (windows.d7.error_bps / 100).toFixed(1),
                        })}
                      </Typography.Text>
                    </Col>
                    <Col xs={12} xl={6}>
                      <Statistic
                        title={t("ai.overviewPulseInvocations")}
                        value={windows.d7.invocations}
                      />
                      <Typography.Text type="secondary">
                        err {windows.d7.errors} · {(windows.d7.error_bps / 100).toFixed(0)}%
                      </Typography.Text>
                    </Col>
                    <Col xs={12} xl={6}>
                      <Statistic
                        title={t("ai.overviewPulseTokens")}
                        value={formatTokenCount(windows.d7.input_tokens + windows.d7.output_tokens)}
                      />
                      <Typography.Text type="secondary">
                        in {formatTokenCount(windows.d7.input_tokens)} · out{" "}
                        {formatTokenCount(windows.d7.output_tokens)}
                      </Typography.Text>
                    </Col>
                    {budgetWindows ? (
                      <Col xs={12} xl={6}>
                        <Statistic
                          title={t("ai.overviewBudgetAlertTitle")}
                          value={budgetAlerts.length}
                        />
                        <Typography.Text type="secondary">
                          {budgetAlerts.length > 0
                            ? budgetAlerts
                                .map((row) =>
                                  t("ai.overviewBudgetAlertHit", {
                                    label: row.label,
                                    pct: (row.used_bps / 100).toFixed(0),
                                    threshold: ((row.alert_threshold_bps ?? 0) / 100).toFixed(0),
                                  }),
                                )
                                .join(" · ")
                            : t("ai.overviewBudgetAlertEmpty")}
                        </Typography.Text>
                      </Col>
                    ) : null}
                  </Row>
                </div>
              </AiSection>
            ) : null}

            <Row gutter={[16, 16]}>
              <Col xs={24} xl={16}>
                <Space orientation="vertical" size="middle" style={{ width: "100%" }}>
                  <AiSection
                    title={t("ai.overviewEffectiveTitle")}
                    description={t("ai.overviewEffectiveHint")}
                    extra={
                      <Button type="link" onClick={() => navigate("/system/infra/ai/routes")}>
                        {t("ai.overviewEffectiveOpenRoutes")}
                      </Button>
                    }
                  >
                    <div data-testid="ai-overview-effective">
                      {effectiveRows.length === 0 ? (
                        <Typography.Text type="secondary">
                          {t("ai.overviewEffectiveEmpty")}
                        </Typography.Text>
                      ) : (
                        <Listy
                          items={effectiveRows}
                          rowKey={(row) => `${row.tenant_id ?? "global"}:${row.route}`}
                          virtual={false}
                          itemRender={(row) => {
                            const targets = configuredTargetsText(row, t);
                            return (
                              <Flex
                                justify="space-between"
                                align="center"
                                gap="middle"
                                style={{ width: "100%", paddingBlock: 8 }}
                              >
                                <Space orientation="vertical" size={0}>
                                  <Space wrap>
                                    <Typography.Text strong>{row.route}</Typography.Text>
                                    <AiStatusTag
                                      status={row.status === "ready" ? "ready" : "failed"}
                                      text={
                                        row.status === "ready"
                                          ? t("ai.statusLabel.ready")
                                          : t("ai.statusLabel.failed")
                                      }
                                    />
                                  </Space>
                                  <Typography.Text type="secondary">
                                    {row.operation}
                                    {row.tenant_id ? ` · ${row.tenant_id}` : ""}
                                  </Typography.Text>
                                  {targets ? (
                                    <Typography.Text type="secondary">{targets}</Typography.Text>
                                  ) : null}
                                </Space>
                                <Space>
                                  <Typography.Text type="secondary">
                                    {row.status === "ready"
                                      ? row.eligible[0]?.alias
                                        ? t("ai.overviewEffectiveEligible", {
                                            alias: row.eligible[0].alias,
                                            count: row.eligible.length,
                                          })
                                        : t("ai.overviewEffectiveEligibleCount", {
                                            count: row.eligible.length,
                                          })
                                      : t("ai.overviewEffectiveGap", {
                                          gap: row.gap ?? "unknown",
                                        })}
                                  </Typography.Text>
                                  <Button
                                    type="link"
                                    onClick={() => navigate("/system/infra/ai/routes")}
                                  >
                                    {t("ai.open")}
                                  </Button>
                                </Space>
                              </Flex>
                            );
                          }}
                        />
                      )}
                    </div>
                  </AiSection>

                  <AiSection
                    title={t("ai.overviewRecentTitle")}
                    description={t("ai.overviewRecentHint")}
                    extra={
                      <Button type="link" onClick={() => navigate("/system/infra/ai/invocations")}>
                        {t("ai.overviewRecentOpenAll")}
                      </Button>
                    }
                  >
                    <div data-testid="ai-overview-recent">
                      {recentDenied ? (
                        <Typography.Text type="secondary">
                          {t("ai.overviewRecentDenied")}
                        </Typography.Text>
                      ) : recentRows.length === 0 ? (
                        <Typography.Text type="secondary">
                          {t("ai.overviewRecentEmpty")}
                        </Typography.Text>
                      ) : (
                        <Listy
                          items={recentRows}
                          rowKey="id"
                          virtual={false}
                          itemRender={(row) => (
                            <Flex
                              justify="space-between"
                              align="center"
                              gap="middle"
                              style={{ width: "100%", paddingBlock: 8 }}
                            >
                              <Space orientation="vertical" size={0}>
                                <Typography.Text strong>{row.route}</Typography.Text>
                                <Typography.Text type="secondary">
                                  {formatInvocationTime(row.created_at)}
                                </Typography.Text>
                              </Space>
                              <Space size="middle">
                                <AiStatusTag
                                  status={row.outcome_unknown ? "outcome_unknown" : row.status}
                                />
                                <Typography.Text type="secondary">
                                  {formatTokenCount(row.usage.input_tokens)} /{" "}
                                  {formatTokenCount(row.usage.output_tokens)}
                                </Typography.Text>
                                <Typography.Text>
                                  {formatCostMicros(row.usage.cost_micros)}
                                </Typography.Text>
                                <Button
                                  type="link"
                                  onClick={() => navigate("/system/infra/ai/invocations")}
                                >
                                  {t("ai.open")}
                                </Button>
                              </Space>
                            </Flex>
                          )}
                        />
                      )}
                    </div>
                  </AiSection>
                </Space>
              </Col>

              <Col xs={24} xl={8}>
                <Space orientation="vertical" size="middle" style={{ width: "100%" }}>
                  {budgetWindows ? (
                    <AiSection title={t("ai.overviewBudgetTitle")}>
                      <div data-testid="ai-overview-budget">
                        {budgetWindows.length === 0 ? (
                          <Typography.Text type="secondary">
                            {t("ai.overviewBudgetEmpty")}
                          </Typography.Text>
                        ) : (
                          <Listy
                            items={budgetWindows}
                            rowKey="policy_id"
                            virtual={false}
                            itemRender={(row) => {
                              const pct = Math.min(100, row.used_bps / 100);
                              return (
                                <Space orientation="vertical" size={4} style={{ width: "100%", paddingBlock: 8 }}>
                                  <Flex justify="space-between">
                                    <Typography.Text strong>{row.label}</Typography.Text>
                                    <Typography.Text>{pct.toFixed(0)}%</Typography.Text>
                                  </Flex>
                                  <Progress
                                    percent={pct}
                                    showInfo={false}
                                    size="small"
                                    status={row.alert_hit ? "exception" : "normal"}
                                  />
                                  <Typography.Text type="secondary">
                                    {formatCostMicros(row.spent_micros)} /{" "}
                                    {formatCostMicros(row.budget_micros)} ·{" "}
                                    {t("ai.overviewBudgetRemain", {
                                      remain: formatCostMicros(row.remaining_micros),
                                    })}
                                  </Typography.Text>
                                </Space>
                              );
                            }}
                          />
                        )}
                      </div>
                    </AiSection>
                  ) : null}

                  <AiSection title={t("ai.overviewMaintainTitle")}>
                    <Space orientation="vertical" size="small" style={{ width: "100%" }}>
                      <Button block type="text" onClick={() => navigate("/system/infra/ai/routes")}>
                        <Flex justify="space-between" style={{ width: "100%" }}>
                          {t("ai.overviewRoutesLink")}
                          <ArrowRightOutlined />
                        </Flex>
                      </Button>
                      <Button block type="text" onClick={() => navigate("/system/infra/ai/usage")}>
                        <Flex justify="space-between" style={{ width: "100%" }}>
                          {t("ai.overviewUsageLink")}
                          <ArrowRightOutlined />
                        </Flex>
                      </Button>
                      <Button block type="text" onClick={() => navigate("/system/infra/ai/connections")}>
                        <Flex justify="space-between" style={{ width: "100%" }}>
                          {t("ai.connectionsTitle")}
                          <ArrowRightOutlined />
                        </Flex>
                      </Button>
                    </Space>
                  </AiSection>
                </Space>
              </Col>
            </Row>
          </>
        )}
      </div>
    </AdminPage>
  );
}
