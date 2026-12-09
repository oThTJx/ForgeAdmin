import { ReloadOutlined } from "@ant-design/icons";
import { adminQueryKeys } from "@/admin/query/keys";
import { queryPolicy } from "@/admin/query/policies";
import { useQueryErrorNotice } from "@/shell/use-query-error-notice";
import { useQuery } from "@tanstack/react-query";
import { Alert, App, Button, Card, Col, Row, Statistic, Typography } from "antd";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/components/AdminPage";
import { aiAdminApi } from "./api";
import { isConfiguredOverview, type AiOverview } from "./types";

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

export function OverviewPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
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

  return (
    <AdminPage
      title={t("ai.overviewTitle")}
      subtitle={t("ai.overviewHint")}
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
      {leakedSecret ? (
        <Alert type="error" showIcon style={{ marginBottom: 16 }} message={t("ai.secretLeak")} />
      ) : null}
      {!overviewQuery.isLoading && !configured ? (
        <Alert
          type="info"
          showIcon
          style={{ marginBottom: 16 }}
          message={t("ai.unconfiguredTitle")}
          description={t("ai.unconfiguredBody")}
        />
      ) : null}
      {configured ? (
        <Alert
          type="success"
          showIcon
          style={{ marginBottom: 16 }}
          message={t("ai.configuredTitle")}
          description={t("ai.configuredBody", {
            version: overview?.control_plane_version ?? 0,
          })}
        />
      ) : null}
      <Row gutter={[16, 16]}>
        {(
          [
            ["connections", overview?.connections],
            ["credentials", overview?.credentials],
            ["deployments", overview?.deployments],
            ["routes", overview?.routes],
            ["prompts", overview?.prompts],
            ["rateLimitPolicies", overview?.rate_limit_policies],
            ["budgetPolicies", overview?.budget_policies],
          ] as const
        ).map(([key, value]) => (
          <Col xs={24} sm={12} md={8} lg={6} key={key}>
            <Card size="small" loading={overviewQuery.isLoading}>
              <Statistic title={t(`ai.stat.${key}`)} value={value ?? 0} />
            </Card>
          </Col>
        ))}
      </Row>
      <Typography.Paragraph type="secondary" style={{ marginTop: 16 }}>
        {t("ai.overviewFooter")}
      </Typography.Paragraph>
    </AdminPage>
  );
}
