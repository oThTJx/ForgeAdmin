import {
  ArrowRightOutlined,
  BarChartOutlined,
  CloudServerOutlined,
  FileTextOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { useTenantUiPolicy } from "@/core/auth/tenant-mode";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { useQueryErrorNotice } from "@/runtime/use-query-error-notice";
import { useQuery } from "@tanstack/react-query";
import { App, Button, Progress } from "antd";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { AiStatusTag } from "../AiUi";
import { aiAdminApi } from "../api";
import { formatCostMicros, formatTokenCount } from "../presentation";
import {
  isConfiguredOverview,
  type AiCostWindow,
  type AiEffectiveRouteRow,
  type AiInvocationView,
  type AiOverview,
} from "../types";

const RECENT_LIMIT = 10;

const EMPTY_WINDOW: AiCostWindow = {
  from_day: "",
  to_day: "",
  invocations: 0,
  errors: 0,
  error_bps: 0,
  cost_micros: 0,
  input_tokens: 0,
  output_tokens: 0,
  media_units: 0,
  source: "invocation",
};

function sortEffectiveRows(rows: AiEffectiveRouteRow[]): AiEffectiveRouteRow[] {
  return [...rows].sort((a, b) => {
    if (a.status !== b.status) return a.status === "blocked" ? -1 : 1;
    return a.route.localeCompare(b.route);
  });
}

function formatInvocationTime(value?: string | null): string {
  if (!value) return "—";
  const normalized = value.endsWith("Z") ? value : `${value}Z`;
  const date = new Date(normalized);
  if (Number.isNaN(date.getTime())) return value.slice(0, 19).replace("T", " ");
  return date.toLocaleString(undefined, {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

export default function OverviewPage() {
  const { t } = useTranslation();
  const tenantUi = useTenantUiPolicy();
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
      return (response.items ?? []) as AiInvocationView[];
    },
    ...queryPolicy.page,
    retry: false,
  });
  useQueryErrorNotice(overviewQuery.error, message.error);

  const overview = (overviewQuery.data as AiOverview | undefined) ?? null;
  const configured = isConfiguredOverview(overview);
  const blockedCount = overview?.effective_blocked ?? 0;
  const readyCount = overview?.effective_ready ?? 0;
  const effectiveRows = sortEffectiveRows(overview?.effective_routes ?? []);
  const windows = overview?.cost_windows;
  const today = windows?.today ?? EMPTY_WINDOW;
  const d7 = windows?.d7 ?? EMPTY_WINDOW;
  const d30 = windows?.d30 ?? EMPTY_WINDOW;
  const mtd = windows?.mtd ?? EMPTY_WINDOW;
  const budgetWindows = overview?.budget_windows ?? [];
  const budgetAlerts = budgetWindows.filter(
    (row) => row.thresholds_crossed_bps.length > 0,
  );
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
    pipeline.filter((step) => step.key !== "prompts").find((step) => step.count === 0) ??
    null;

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

  const costTiles = [
    { key: "today", label: t("ai.overviewCostToday"), window: today },
    { key: "d7", label: t("ai.overviewCostD7"), window: d7 },
    { key: "d30", label: t("ai.overviewCostD30"), window: d30 },
    { key: "mtd", label: t("ai.overviewCostMtd"), window: mtd },
  ] as const;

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
          {t("common.refresh")}
        </Button>
      }
    >
      <div className={`fa-ai-overview${configured ? " is-ops" : " is-setup"}`}>
        <section
          className={`fa-ai-control-status ${
            !configured ? "is-empty" : blockedCount > 0 ? "is-attention" : "is-ready"
          }`}
          data-testid="ai-overview-status"
          aria-busy={overviewQuery.isLoading}
        >
          <div className="fa-ai-control-status-main">
            <div className="fa-ai-control-status-meta">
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
                <span data-testid="ai-overview-effective-count">
                  {t("ai.overviewEffectiveReady", { count: readyCount })}
                  {" · "}
                  {t("ai.overviewEffectiveBlocked", { count: blockedCount })}
                </span>
              ) : (
                <span>
                  {t("ai.configuredBody", {
                    version: overview?.control_plane_version ?? 0,
                  })}
                </span>
              )}
            </div>
            <h2>
              {!configured ? t("ai.overviewStartTitle") : t("ai.overviewOpsTitle")}
            </h2>
            <p>
              {!configured
                ? nextStep
                  ? t("ai.overviewNextStepBody", { step: nextStep.title })
                  : t("ai.overviewStartBody")
                : blockedCount > 0
                  ? t("ai.overviewReadyBodyBlocked", { count: blockedCount })
                  : t("ai.overviewOpsBody")}
            </p>
          </div>
          <div className="fa-ai-control-status-actions">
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
          </div>
        </section>

        {!configured ? (
          <section className="fa-ai-overview-chain" data-testid="ai-overview-chain">
            <header className="fa-ai-overview-section-head">
              <div>
                <h3>{t("ai.overviewChainTitle")}</h3>
                <p>{t("ai.overviewChainHint")}</p>
              </div>
            </header>
            <div className="fa-ai-overview-chain-list">
              {pipeline.map((step) => (
                <button
                  key={step.key}
                  type="button"
                  className="fa-ai-overview-chain-row"
                  onClick={() => navigate(step.path)}
                >
                  <span className="fa-ai-overview-chain-copy">
                    <strong>{step.title}</strong>
                  </span>
                  <span
                    className={`fa-ai-overview-chain-state${
                      step.count > 0 ? " is-ready" : ""
                    }`}
                  >
                    {step.count > 0
                      ? t("ai.overviewConfigured")
                      : t("ai.overviewPending")}
                  </span>
                  <span className="fa-ai-overview-chain-count">{step.count}</span>
                  <ArrowRightOutlined />
                </button>
              ))}
            </div>
          </section>
        ) : (
          <>
            <section
              className="fa-ai-overview-cost"
              data-testid="ai-overview-cost"
              aria-label={t("ai.overviewCostTitle")}
            >
              <header className="fa-ai-overview-section-head">
                <div>
                  <h3>{t("ai.overviewCostTitle")}</h3>
                </div>
                <Button type="link" onClick={() => navigate("/system/infra/ai/usage")}>
                  {t("ai.overviewUsageLink")}
                </Button>
              </header>
              <div className="fa-ai-overview-cost-grid">
                {costTiles.map((tile) => (
                  <button
                    key={tile.key}
                    type="button"
                    className="fa-ai-overview-cost-tile"
                    onClick={() => navigate("/system/infra/ai/usage")}
                  >
                    <span className="fa-ai-overview-cost-label">{tile.label}</span>
                    <strong className="fa-ai-overview-cost-value">
                      {formatCostMicros(tile.window.cost_micros)}
                    </strong>
                    <span className="fa-ai-overview-cost-meta">
                      {t("ai.overviewCostCallsErr", {
                        calls: tile.window.invocations,
                        errors: tile.window.errors,
                      })}
                    </span>
                  </button>
                ))}
              </div>
            </section>

            <section className="fa-ai-overview-ops-strip" data-testid="ai-overview-ops-strip">
              <div>
                <span>{t("ai.overviewD7Summary")}</span>
                <strong>{formatCostMicros(d7.cost_micros)}</strong>
                <small>
                  {t("ai.overviewErrorRate", {
                    pct: (d7.error_bps / 100).toFixed(1),
                  })}
                </small>
              </div>
              <div>
                <span>{t("ai.overviewPulseInvocations")}</span>
                <strong>{d7.invocations}</strong>
                <small>
                  err {d7.errors}
                  {" · "}
                  {(d7.error_bps / 100).toFixed(0)}%
                </small>
              </div>
              <div>
                <span>{t("ai.overviewPulseTokens")}</span>
                <strong>
                  {formatTokenCount(d7.input_tokens + d7.output_tokens)}
                </strong>
                <small>
                  in {formatTokenCount(d7.input_tokens)} · out{" "}
                  {formatTokenCount(d7.output_tokens)}
                </small>
              </div>
              <div>
                <span>{t("ai.overviewBudgetAlertTitle")}</span>
                <strong>{String(budgetAlerts.length)}</strong>
                <small>
                  {budgetAlerts.length > 0
                    ? budgetAlerts
                        .map((row) =>
                          t("ai.overviewBudgetAlertHit", {
                            label: row.name,
                            pct: (row.used_bps / 100).toFixed(0),
                            threshold: (
                              (row.thresholds_crossed_bps[
                                row.thresholds_crossed_bps.length - 1
                              ] ?? 0) / 100
                            ).toFixed(0),
                          }),
                        )
                        .join(" · ")
                    : t("ai.overviewBudgetAlertEmpty")}
                </small>
              </div>
            </section>

            <div className="fa-ai-overview-layout">
              <div className="fa-ai-overview-main">
                <section
                  className="fa-ai-overview-effective"
                  data-testid="ai-overview-effective"
                >
                  <header className="fa-ai-overview-section-head">
                    <div>
                      <h3>{t("ai.overviewEffectiveTitle")}</h3>
                      <p>{t("ai.overviewEffectiveHint")}</p>
                    </div>
                    <Button
                      type="link"
                      onClick={() => navigate("/system/infra/ai/routes")}
                    >
                      {t("ai.overviewEffectiveOpenRoutes")}
                    </Button>
                  </header>
                  {effectiveRows.length === 0 ? (
                    <p className="fa-ai-overview-panel-empty">
                      {t("ai.overviewEffectiveEmpty")}
                    </p>
                  ) : (
                    <div className="fa-ai-overview-effective-list">
                      {effectiveRows.map((row) => (
                        <button
                          key={`${row.tenant_id ?? "global"}:${row.route}`}
                          type="button"
                          className={`fa-ai-overview-effective-row is-${row.status}`}
                          onClick={() => navigate("/system/infra/ai/routes")}
                        >
                          <span className="fa-ai-overview-effective-route">
                            <strong>{row.route}</strong>
                            <small>
                              {row.operation}
                              {tenantUi.mode === "required" && row.tenant_id
                                ? ` · ${row.tenant_id}`
                                : ""}
                            </small>
                          </span>
                          <AiStatusTag
                            status={row.status === "ready" ? "ready" : "failed"}
                            text={
                              row.status === "ready"
                                ? t("ai.statusLabel.ready")
                                : t("ai.statusLabel.failed")
                            }
                          />
                          <span className="fa-ai-overview-effective-meta">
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
                          </span>
                          <ArrowRightOutlined />
                        </button>
                      ))}
                    </div>
                  )}
                </section>

                <section
                  className="fa-ai-overview-recent"
                  data-testid="ai-overview-recent"
                >
                  <header className="fa-ai-overview-section-head">
                    <div>
                      <h3>{t("ai.overviewRecentTitle")}</h3>
                      <p>{t("ai.overviewRecentHint")}</p>
                    </div>
                    <Button
                      type="link"
                      onClick={() => navigate("/system/infra/ai/invocations")}
                    >
                      {t("ai.overviewRecentOpenAll")}
                    </Button>
                  </header>
                  {recentDenied ? (
                    <p className="fa-ai-overview-panel-empty">
                      {t("ai.overviewRecentDenied")}
                    </p>
                  ) : recentRows.length === 0 ? (
                    <p className="fa-ai-overview-panel-empty">
                      {t("ai.overviewRecentEmpty")}
                    </p>
                  ) : (
                    <div className="fa-ai-overview-recent-list">
                      {recentRows.map((row) => (
                        <button
                          key={row.id}
                          type="button"
                          className="fa-ai-overview-recent-row"
                          onClick={() => navigate("/system/infra/ai/invocations")}
                        >
                          <span className="fa-ai-overview-recent-route">
                            <strong>{row.route}</strong>
                            <small>{formatInvocationTime(row.created_at)}</small>
                          </span>
                          <AiStatusTag
                            status={
                              row.outcome_unknown ? "outcome_unknown" : row.status
                            }
                          />
                          <span className="fa-ai-overview-recent-meta">
                            <span>
                              {formatTokenCount(row.usage?.input_tokens)}
                              {" / "}
                              {formatTokenCount(row.usage?.output_tokens)}
                            </span>
                            <span>
                              {formatCostMicros(
                                row.usage?.cost_micros ?? row.cost_micros,
                              )}
                            </span>
                          </span>
                          <ArrowRightOutlined />
                        </button>
                      ))}
                    </div>
                  )}
                </section>
              </div>

              <aside className="fa-ai-overview-rail">
                <section
                  className="fa-ai-overview-budget"
                  data-testid="ai-overview-budget"
                >
                  <header className="fa-ai-overview-section-head">
                    <div>
                      <h3>{t("ai.overviewBudgetTitle")}</h3>
                      <p>{t("ai.overviewBudgetHint")}</p>
                    </div>
                    <Button
                      type="link"
                      onClick={() => navigate("/system/infra/ai/budgets")}
                    >
                      {t("ai.overviewBudgetLink")}
                    </Button>
                  </header>
                  {budgetWindows.length === 0 ? (
                    <p className="fa-ai-overview-panel-empty">
                      {t("ai.overviewBudgetEmpty")}
                    </p>
                  ) : (
                    <ul className="fa-ai-overview-budget-list">
                      {budgetWindows.map((row) => {
                        const pct = Math.min(100, row.used_bps / 100);
                        return (
                          <li key={row.policy_id}>
                            <div className="fa-ai-overview-budget-head">
                              <strong>{row.name}</strong>
                              <span>{pct.toFixed(0)}%</span>
                            </div>
                            <Progress
                              percent={pct}
                              showInfo={false}
                              size="small"
                              status={row.thresholds_crossed_bps.length > 0 ? "exception" : "normal"}
                            />
                            <small>
                              {formatCostMicros(row.spent_micros)}
                              {" / "}
                              {formatCostMicros(row.limit_micros)}
                              {" · "}
                              {t("ai.overviewBudgetRemain", {
                                remain: formatCostMicros(row.remaining_micros),
                              })}
                            </small>
                          </li>
                        );
                      })}
                    </ul>
                  )}
                </section>

                <nav className="fa-ai-overview-quick" aria-label={t("ai.overviewMaintainTitle")}>
                  <button type="button" onClick={() => navigate("/system/infra/ai/routes")}>
                    {t("ai.overviewRoutesLink")}
                    <ArrowRightOutlined />
                  </button>
                  <button type="button" onClick={() => navigate("/system/infra/ai/budgets")}>
                    {t("ai.overviewBudgetLink")}
                    <ArrowRightOutlined />
                  </button>
                  <button type="button" onClick={() => navigate("/system/infra/ai/usage")}>
                    {t("ai.overviewUsageLink")}
                    <ArrowRightOutlined />
                  </button>
                  <button
                    type="button"
                    onClick={() => navigate("/system/infra/ai/connections")}
                  >
                    {t("ai.connectionsTitle")}
                    <ArrowRightOutlined />
                  </button>
                </nav>
              </aside>
            </div>
          </>
        )}
      </div>
    </AdminPage>
  );
}
