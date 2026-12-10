import { ReloadOutlined } from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
import { useQuery } from "@tanstack/react-query";
import {
  Alert,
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
  AiFilterGrid,
  AiOperationTag,
  AiPageToolbar,
  AiSection,
  AiStatusTag,
} from "../AiUi";
import { aiAdminApi } from "../api";
import { formatTokenCount } from "../presentation";
import { containsSecretMaterial } from "../usageAggregate";
import type { AiInvocationFilter, AiInvocationView } from "../types";

const DEFAULT_FILTER: AiInvocationFilter = {
  limit: 20,
  offset: 0,
  sort: "created_at_desc",
};

export default function InvocationsPage() {
  const { t } = useTranslation();
  const [filter, setFilter] = useState<AiInvocationFilter>(DEFAULT_FILTER);
  const [detail, setDetail] = useState<AiInvocationView | null>(null);
  const [form] = Form.useForm<AiInvocationFilter>();

  const listQuery = useQuery({
    queryKey: adminQueryKeys.ai.invocations(filter),
    queryFn: async () => {
      const response = await aiAdminApi.listInvocations(filter);
      return {
        items: (response.items ?? []) as AiInvocationView[],
        total: Number(response.total ?? response.items?.length ?? 0),
      };
    },
    ...queryPolicy.page,
  });

  const rows = listQuery.data?.items ?? [];
  const leaked = containsSecretMaterial(listQuery.data) || containsSecretMaterial(detail);

  return (
    <AdminPage
      className="fa-ai-page"
      title={t("ai.invocationsTitle")}
      subtitle={t("ai.invocationsHint")}
      extra={
        <AiPageToolbar>
          <Button
            icon={<ReloadOutlined />}
            onClick={() => void listQuery.refetch()}
            loading={listQuery.isFetching}
          >
            {t("ai.refresh")}
          </Button>
        </AiPageToolbar>
      }
    >
      {leaked ? <Alert type="error" showIcon message={t("ai.secretLeak")} /> : null}
      <section className="fa-ai-panel">
        <header className="fa-ai-panel-head">
          <div>
            <h3>{t("ai.filterResults")}</h3>
          </div>
        </header>
        <Form
          form={form}
          layout="vertical"
          initialValues={filter}
          onFinish={(values) =>
            setFilter((previous) => ({
              ...previous,
              ...values,
              outcome_unknown: values.outcome_unknown ? true : undefined,
              limit: previous.limit ?? 20,
              offset: 0,
              sort: values.sort ?? previous.sort,
            }))
          }
         requiredMark="optional">
          <AiFilterGrid>
            <Form.Item name="route" label={t("ai.routeKey")}>
              <Input data-testid="filter-route" allowClear />
            </Form.Item>
            <Form.Item name="tenant_id" label={t("ai.tenantId")}>
              <Input data-testid="filter-tenant" allowClear />
            </Form.Item>
            <Form.Item name="operation" label={t("ai.operation")}>
              <Input data-testid="filter-operation" allowClear />
            </Form.Item>
            <Form.Item name="provider" label={t("ai.provider")}>
              <Input data-testid="filter-provider" allowClear />
            </Form.Item>
            <Form.Item name="deployment_id" label={t("ai.deployment")}>
              <Input data-testid="filter-deployment" allowClear />
            </Form.Item>
            <Form.Item name="status" label={t("ai.status")}>
              <Input data-testid="filter-status" allowClear />
            </Form.Item>
            <Form.Item name="from" label={t("ai.from")}>
              <Input data-testid="filter-from" allowClear placeholder="ISO 8601" />
            </Form.Item>
            <Form.Item name="to" label={t("ai.to")}>
              <Input data-testid="filter-to" allowClear placeholder="ISO 8601" />
            </Form.Item>
            <Form.Item
              name="outcome_unknown"
              label={t("ai.outcomeUnknown")}
              valuePropName="checked"
            >
              <Switch data-testid="filter-outcome-unknown" />
            </Form.Item>
            <Form.Item name="sort" label={t("ai.sort")}>
              <Select
                data-testid="filter-sort"
                options={[
                  { value: "created_at_desc", label: t("ai.sortNewest") },
                  { value: "created_at_asc", label: t("ai.sortOldest") },
                ]}
              />
            </Form.Item>
            <Form.Item name="limit" hidden>
              <Input />
            </Form.Item>
            <Form.Item name="offset" hidden>
              <Input />
            </Form.Item>
            <div className="fa-ai-filter-actions">
              <Button
                onClick={() => {
                  form.resetFields();
                  setFilter(DEFAULT_FILTER);
                }}
              >
                {t("ai.clearFilters")}
              </Button>
              <Button type="primary" htmlType="submit">
                {t("ai.applyFilters")}
              </Button>
            </div>
          </AiFilterGrid>
        </Form>
      </section>

      <div data-testid="invocation-filter-key" hidden>
        {JSON.stringify(adminQueryKeys.ai.invocations(filter))}
      </div>

      <AiDataSurface>
        <Table
          className="fa-responsive-table"
          rowKey="id"
          loading={listQuery.isFetching}
          dataSource={rows}
          locale={{
            emptyText: (
              <AiEmptyState
                title={t("ai.emptyInvocationsTitle")}
                description={t("ai.emptyInvocationsBody")}
              />
            ),
          }}
        pagination={{
          current: Math.floor((filter.offset ?? 0) / (filter.limit ?? 20)) + 1,
          pageSize: filter.limit ?? 20,
          total: listQuery.data?.total ?? 0,
          onChange: (page, pageSize) =>
            setFilter((previous) => ({
              ...previous,
              limit: pageSize,
              offset: (page - 1) * pageSize,
            })),
        }}
        columns={[
          {
            title: "ID",
            dataIndex: "id",
            onCell: responsiveTableCell("ID"),
            render: (value: string, row: AiInvocationView) => (
              <AiEntityIdentity
                title={<AiCodeValue>{value}</AiCodeValue>}
                subtitle={row.created_at ?? "—"}
                meta={<AiStatusTag status={row.status} />}
              />
            ),
          },
          {
            title: t("ai.routeKey"),
            dataIndex: "route",
            onCell: responsiveTableCell(t("ai.routeKey")),
            render: (value: string) => <AiCodeValue>{value}</AiCodeValue>,
          },
          {
            title: t("ai.operation"),
            dataIndex: "operation",
            onCell: responsiveTableCell(t("ai.operation")),
            render: (value: string) => <AiOperationTag operation={value} />,
          },
          {
            title: t("ai.provider"),
            dataIndex: "provider",
            onCell: responsiveTableCell(t("ai.provider")),
            render: (value?: string) => value ?? "—",
          },
          {
            title: t("ai.outcomeUnknown"),
            dataIndex: "outcome_unknown",
            onCell: responsiveTableCell(t("ai.outcomeUnknown")),
            render: (value?: boolean) =>
              value ? (
                <AiStatusTag
                  status="outcome_unknown"
                  testId="outcome-unknown-tag"
                />
              ) : (
                "—"
              ),
          },
          {
            title: t("ai.actions"),
            key: "actions",
            onCell: responsiveTableCell(t("ai.actions")),
            render: (_: unknown, row: AiInvocationView) => (
              <Button size="small" onClick={() => setDetail(row)}>
                {t("ai.open")}
              </Button>
            ),
          },
        ]}
        />
      </AiDataSurface>

      <Drawer
        title={detail?.id ?? ""}
        open={Boolean(detail)}
        onClose={() => setDetail(null)}
        width={DIALOG_WIDTHS.detailDrawer}
        destroyOnHidden
      >
        {detail ? (
          <Space direction="vertical" style={{ width: "100%" }} size="large">
            {detail.outcome_unknown ? (
              <Alert
                type="warning"
                showIcon
                data-testid="detail-outcome-unknown"
                message={t("ai.outcomeUnknown")}
                description={t("ai.overviewSafetyRules")}
              />
            ) : null}
            <div className="fa-ai-detail-summary">
              <div className="fa-ai-detail-stat">
                <span>{t("ai.routeKey")}</span>
                <strong>{detail.route}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.status")}</span>
                <strong>
                  <AiStatusTag status={detail.status} />
                </strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.controlPlaneVersion")}</span>
                <strong data-testid="detail-cp-version">
                  {detail.control_plane_version ?? "—"}
                </strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.admissionDecision")}</span>
                <strong data-testid="detail-admission">
                  {detail.admission_decision ?? "—"}
                </strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.rateDelayedMs")}</span>
                <strong data-testid="detail-rate-delayed">
                  {detail.rate_delayed_ms ?? 0}
                </strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.inputTokens")}</span>
                <strong>{formatTokenCount(detail.usage?.input_tokens)}</strong>
              </div>
            </div>

            <AiSection
              title={t("ai.sectionAttempts")}
              description={t("ai.sectionAttemptsHint")}
            >
              {detail.attempts?.length ? (
                <div className="fa-ai-attempt-list">
                  {detail.attempts.map((attempt) => (
                    <div key={`${attempt.index}-${attempt.deployment_id}`} className="fa-ai-attempt">
                      <div className="fa-ai-attempt-index">{attempt.index + 1}</div>
                      <div className="fa-ai-attempt-body">
                        <div className="fa-ai-attempt-head">
                          <Typography.Text strong>{attempt.deployment_id}</Typography.Text>
                          <AiStatusTag status={attempt.status} />
                          {attempt.provider ? <Tag>{attempt.provider}</Tag> : null}
                          <Typography.Text type="secondary">
                            {attempt.latency_ms ?? "—"} {t("ai.milliseconds")}
                          </Typography.Text>
                        </div>
                        {attempt.error_code || attempt.error_message ? (
                          <p data-testid="attempt-error">
                            {attempt.error_code ? `${attempt.error_code}: ` : ""}
                            {attempt.error_message ?? "—"}
                          </p>
                        ) : null}
                      </div>
                    </div>
                  ))}
                </div>
              ) : (
                <Typography.Text type="secondary">—</Typography.Text>
              )}
            </AiSection>
          </Space>
        ) : null}
      </Drawer>
    </AdminPage>
  );
}
