import {
  ApiOutlined,
  ArrowRightOutlined,
  BarChartOutlined,
  CloudServerOutlined,
  FileTextOutlined,
  ReloadOutlined,
  SafetyCertificateOutlined,
} from "@ant-design/icons";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { useQueryErrorNotice } from "@/runtime/use-query-error-notice";
import { useQuery } from "@tanstack/react-query";
import { Alert, App, Button } from "antd";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { AiStatusTag } from "../AiUi";
import { aiAdminApi } from "../api";
import { isConfiguredOverview, type AiOverview } from "../types";

function asOverview(data: unknown): AiOverview | null {
  if (!data || typeof data !== "object") return null;
  const row = data as Record<string, unknown>;
  return {
    control_plane_version: Number(row.control_plane_version ?? 0),
    connections: Number(row.connections ?? 0),
    credentials: Number(row.credentials ?? 0),
    deployments: Number(row.deployments ?? 0),
    routes: Number(row.routes ?? 0),
    prompts: Number(row.prompts ?? 0),
    rate_limit_policies: Number(row.rate_limit_policies ?? 0),
    budget_policies: Number(row.budget_policies ?? 0),
  };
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
  useQueryErrorNotice(overviewQuery.error, message.error);

  const overview = asOverview(overviewQuery.data);
  const configured = isConfiguredOverview(overview);
  const encoded = JSON.stringify(overviewQuery.data ?? {});
  const leakedSecret =
    encoded.includes("sk-") ||
    encoded.includes("api_key") ||
    encoded.includes("secret_value");
  const configuredCount = [
    overview?.connections,
    overview?.deployments,
    overview?.routes,
    overview?.prompts,
  ].filter((count) => (count ?? 0) > 0).length;

  const pipeline = [
    {
      key: "connections",
      title: t("ai.overviewStepConnections"),
      hint: t("ai.overviewStepConnectionsHint"),
      count: overview?.connections ?? 0,
      path: "/system/infra/ai/connections",
    },
    {
      key: "models",
      title: t("ai.overviewStepModels"),
      hint: t("ai.overviewStepModelsHint"),
      count: overview?.deployments ?? 0,
      path: "/system/infra/ai/models",
    },
    {
      key: "routes",
      title: t("ai.overviewStepRoutes"),
      hint: t("ai.overviewStepRoutesHint"),
      count: overview?.routes ?? 0,
      path: "/system/infra/ai/routes",
    },
    {
      key: "prompts",
      title: t("ai.overviewStepPrompts"),
      hint: t("ai.overviewStepPromptsHint"),
      count: overview?.prompts ?? 0,
      path: "/system/infra/ai/prompts",
    },
  ] as const;

  return (
    <AdminPage
      className="fa-ai-page"
      title={t("ai.overviewTitle")}
      extra={
        <Button
          icon={<ReloadOutlined />}
          onClick={() => void overviewQuery.refetch()}
          loading={overviewQuery.isFetching}
        >
          {t("ai.refresh")}
        </Button>
      }
    >
      <div className="fa-ai-overview">
        {leakedSecret ? (
          <Alert type="error" showIcon message={t("ai.secretLeak")} />
        ) : null}

        <section
          className={`fa-ai-control-status ${configured ? "is-ready" : "is-empty"}`}
          data-testid="ai-overview-status"
          aria-busy={overviewQuery.isLoading}
        >
          <div className="fa-ai-control-status-main">
            <div className="fa-ai-control-status-meta">
              <AiStatusTag
                status={configured ? "ready" : "config"}
                text={configured ? t("ai.configuredTitle") : t("ai.unconfiguredTitle")}
              />
              <span className="fa-ai-eyebrow">
                {t("ai.overviewConfiguredCount", { count: configuredCount })}
              </span>
            </div>
            <div className="fa-ai-control-status-title">
              <h2>
                {configured ? t("ai.overviewReadyTitle") : t("ai.overviewStartTitle")}
              </h2>
              <span>
                {t("ai.configuredBody", {
                  version: overview?.control_plane_version ?? 0,
                })}
              </span>
            </div>
            <p>
              {configured
                ? t("ai.overviewReadyBody", {
                    version: overview?.control_plane_version ?? 0,
                  })
                : t("ai.overviewStartBody")}
            </p>
          </div>
          <div className="fa-ai-control-status-actions">
            <Button
              type="primary"
              icon={<CloudServerOutlined />}
              onClick={() => navigate("/system/infra/ai/connections")}
            >
              {configured ? t("ai.connectionsTitle") : t("ai.addConnection")}
            </Button>
            <Button
              icon={<FileTextOutlined />}
              onClick={() => navigate("/system/infra/ai/invocations")}
            >
              {t("ai.overviewInvocationsLink")}
            </Button>
          </div>
        </section>

        <div className="fa-ai-overview-layout">
          <section className="fa-ai-overview-chain" data-testid="ai-overview-chain">
            <header className="fa-ai-overview-section-head">
              <div>
                <span className="fa-ai-eyebrow">{t("ai.overviewQuickLinks")}</span>
                <h3>{t("ai.overviewChainTitle")}</h3>
                <p>{t("ai.overviewChainHint")}</p>
              </div>
            </header>
            <div className="fa-ai-overview-chain-list">
              {pipeline.map((step, index) => (
                <button
                  key={step.key}
                  type="button"
                  className="fa-ai-overview-chain-row"
                  onClick={() => navigate(step.path)}
                >
                  <span className="fa-ai-overview-chain-index">
                    {String(index + 1).padStart(2, "0")}
                  </span>
                  <span className="fa-ai-overview-chain-copy">
                    <strong>{step.title}</strong>
                    <small>{step.hint}</small>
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

          <aside className="fa-ai-overview-rail">
            <section className="fa-ai-overview-facts">
              <header>
                <span className="fa-ai-eyebrow">{t("ai.overviewOperationalLinks")}</span>
                <h3>{t("ai.overviewControlFacts")}</h3>
              </header>
              <dl>
                <div>
                  <dt>{t("ai.stat.credentials")}</dt>
                  <dd>{overview?.credentials ?? 0}</dd>
                </div>
                <div>
                  <dt>{t("ai.stat.rateLimitPolicies")}</dt>
                  <dd>{overview?.rate_limit_policies ?? 0}</dd>
                </div>
                <div>
                  <dt>{t("ai.stat.budgetPolicies")}</dt>
                  <dd>{overview?.budget_policies ?? 0}</dd>
                </div>
              </dl>
              <div className="fa-ai-overview-rail-links">
                <button type="button" onClick={() => navigate("/system/infra/ai/usage")}>
                  <BarChartOutlined />
                  <span>
                    <strong>{t("ai.overviewUsageLink")}</strong>
                    <small>{t("ai.overviewUsageHint")}</small>
                  </span>
                  <ArrowRightOutlined />
                </button>
                <button type="button" onClick={() => navigate("/system/infra/ai/invocations")}>
                  <ApiOutlined />
                  <span>
                    <strong>{t("ai.overviewInvocationsLink")}</strong>
                    <small>{t("ai.overviewInvocationsHint")}</small>
                  </span>
                  <ArrowRightOutlined />
                </button>
              </div>
            </section>

            <section className="fa-ai-overview-safety">
              <header>
                <h3>{t("ai.overviewSafetyTitle")}</h3>
                <p>{t("ai.overviewSafetyRules")}</p>
              </header>
              <ul className="fa-ai-safety-list">
                <li>
                  <SafetyCertificateOutlined />
                  <span>{t("ai.secretHint")}</span>
                </li>
                <li>
                  <SafetyCertificateOutlined />
                  <span>{t("ai.overviewTenantAuthority")}</span>
                </li>
                <li>
                  <SafetyCertificateOutlined />
                  <span>{t("ai.overviewOutcomeUnknownRule")}</span>
                </li>
              </ul>
            </section>
          </aside>
        </div>

      </div>
    </AdminPage>
  );
}
