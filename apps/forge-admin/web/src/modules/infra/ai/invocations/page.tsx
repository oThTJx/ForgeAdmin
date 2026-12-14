import { ReloadOutlined } from "@ant-design/icons";
import { useTenantUiPolicy } from "@/core/auth/tenant-mode";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
import { useQuery } from "@tanstack/react-query";
import {
  Alert,
  Button,
  Card,
  Col,
  DatePicker,
  Drawer,
  Form,
  Row,
  Select,
  Space,
  Statistic,
  Table,
  Typography,
} from "antd";
import type { Dayjs } from "dayjs";
import dayjs from "dayjs";
import { useMemo, useState } from "react";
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
import { formatCostMicros, formatTokenCount } from "../presentation";
import { SUPPORTED_OPERATIONS } from "../presets";
import type { AiInvocationFilter, AiInvocationView } from "../types";

const INVOCATION_STATUSES = [
  "ok",
  "failed",
  "outcome_unknown",
  "pending",
  "cancelled",
] as const;

type FilterForm = {
  route?: string;
  status?: string;
  operation?: string;
  range?: [Dayjs, Dayjs] | null;
};

function isoDay(offsetDays: number): string {
  const date = new Date();
  date.setUTCDate(date.getUTCDate() + offsetDays);
  return date.toISOString().slice(0, 10);
}

function defaultRange(): [Dayjs, Dayjs] {
  return [dayjs(isoDay(-6)), dayjs(isoDay(0))];
}

function toApiFilter(
  values: FilterForm,
  paging: Pick<AiInvocationFilter, "page" | "pageSize">,
): AiInvocationFilter {
  const range = values.range ?? defaultRange();
  return {
    route: values.route || undefined,
    status: values.status || undefined,
    operation: values.operation || undefined,
    from: range[0].format("YYYY-MM-DD"),
    to: range[1].format("YYYY-MM-DD"),
    page: paging.page ?? 1,
    pageSize: paging.pageSize ?? 20,
  };
}

function errorRateBps(errors: number, invocations: number): number {
  if (invocations <= 0) return 0;
  return Math.round((errors * 10_000) / invocations);
}

function routeLabel(
  key: string,
  routes: Array<{ key: string; display_name: string }>,
): string {
  const match = routes.find((route) => route.key === key);
  return match ? `${match.display_name} · ${key}` : key;
}

export default function InvocationsPage() {
  const { t } = useTranslation();
  const tenantUi = useTenantUiPolicy();
  const [filter, setFilter] = useState<AiInvocationFilter>(() =>
    toApiFilter({ range: defaultRange() }, { page: 1, pageSize: 20 }),
  );
  const [detail, setDetail] = useState<AiInvocationView | null>(null);
  const [form] = Form.useForm<FilterForm>();

  const listQuery = useQuery({
    queryKey: adminQueryKeys.ai.invocations(filter),
    queryFn: async () => {
      const response = await aiAdminApi.listInvocations(filter);
      return {
        items: response.items,
        total: response.total,
      };
    },
    ...queryPolicy.page,
  });

  const usageFilter = useMemo(
    () => ({
      group_by: "day" as const,
      route: filter.route,
      from: filter.from,
      to: filter.to,
    }),
    [filter.from, filter.route, filter.to],
  );

  const usageQuery = useQuery({
    queryKey: adminQueryKeys.ai.usage(usageFilter),
    queryFn: async () => {
      const response = await aiAdminApi.listUsage(usageFilter);
      return response.items;
    },
    ...queryPolicy.page,
    retry: false,
  });

  const routesQuery = useQuery({
    queryKey: adminQueryKeys.ai.routes(),
    queryFn: async () => {
      const response = await aiAdminApi.listRoutes();
      return response.items;
    },
    ...queryPolicy.reference,
  });

  const modelsQuery = useQuery({
    queryKey: adminQueryKeys.ai.models(),
    queryFn: async () => {
      const response = await aiAdminApi.listModels();
      return response.items;
    },
    ...queryPolicy.reference,
  });

  const routes = routesQuery.data ?? [];
  const rows = listQuery.data?.items ?? [];
  const modelAlias = useMemo(() => {
    const map = new Map<string, string>();
    for (const model of modelsQuery.data ?? []) {
      map.set(model.id, model.alias || model.id);
    }
    return map;
  }, [modelsQuery.data]);

  const applyRange = (days: number) => {
    const range: [Dayjs, Dayjs] = [
      dayjs(isoDay(-(days - 1))),
      dayjs(isoDay(0)),
    ];
    const next = toApiFilter(
      {
        route: filter.route,
        status: filter.status,
        operation: filter.operation,
        range,
      },
      { page: 1, pageSize: filter.pageSize ?? 20 },
    );
    form.setFieldsValue({
      route: next.route,
      status: next.status,
      operation: next.operation,
      range,
    });
    setFilter(next);
  };

  const totals = (usageQuery.data ?? []).reduce<{
    invocations: number;
    errors: number;
    input: number;
    output: number;
    cost: number;
    media: number;
  }>(
    (sum, row) => ({
      invocations: sum.invocations + row.invocations,
      errors: sum.errors + (row.errors ?? 0),
      input: sum.input + row.input_tokens,
      output: sum.output + row.output_tokens,
      cost: sum.cost + row.cost_micros,
      media: sum.media + row.media_units,
    }),
    { invocations: 0, errors: 0, input: 0, output: 0, cost: 0, media: 0 },
  );
  const totalTokens = totals.input + totals.output;
  const avgCost =
    totals.invocations > 0 ? Math.round(totals.cost / totals.invocations) : 0;
  const avgTokens =
    totals.invocations > 0 ? Math.round(totalTokens / totals.invocations) : 0;
  const errBps = errorRateBps(totals.errors, totals.invocations);
  const matchedTotal = listQuery.data?.total ?? 0;

  const finishedAt = (row: AiInvocationView) => {
    if (!row.finished_at_unix_ms) return "—";
    return dayjs(row.finished_at_unix_ms).toISOString();
  };

  return (
    <AdminPage
      className="fa-ai-page"
      title={t("ai.invocationsTitle")}
      subtitle={t("ai.invocationsHint")}
      extra={
        <AiPageToolbar>
          <Button
            data-testid="invocations-range-7d"
            onClick={() => applyRange(7)}
          >
            {t("ai.usageRange7d")}
          </Button>
          <Button
            data-testid="invocations-range-30d"
            onClick={() => applyRange(30)}
          >
            {t("ai.usageRange30d")}
          </Button>
          <Button
            icon={<ReloadOutlined />}
            onClick={() => {
              void listQuery.refetch();
              void usageQuery.refetch();
            }}
            loading={listQuery.isFetching || usageQuery.isFetching}
          >
            {t("common.refresh")}
          </Button>
        </AiPageToolbar>
      }
    >
      <AiSection title={t("ai.filterResults")}>
        <Form
          form={form}
          layout="vertical"
          initialValues={{
            route: filter.route,
            status: filter.status,
            operation: filter.operation,
            range: defaultRange(),
          }}
          onFinish={(values) =>
            setFilter(
              toApiFilter(values, {
                page: 1,
                pageSize: filter.pageSize ?? 20,
              }),
            )
          }
          requiredMark="optional"
        >
          <AiFilterGrid>
            <Form.Item name="route" label={t("ai.routeKey")}>
              <Select
                allowClear
                showSearch
                optionFilterProp="label"
                data-testid="filter-route"
                placeholder={t("ai.selectRoute")}
                options={routes.map((route) => ({
                  value: route.key,
                  label: `${route.display_name} · ${route.key}`,
                }))}
              />
            </Form.Item>
            <Form.Item name="operation" label={t("ai.operation")}>
              <Select
                allowClear
                showSearch
                optionFilterProp="label"
                data-testid="filter-operation"
                placeholder={t("ai.operation")}
                options={SUPPORTED_OPERATIONS.map((operation) => ({
                  value: operation,
                  label: t(`ai.operationLabel.${operation}`),
                }))}
              />
            </Form.Item>
            <Form.Item name="status" label={t("ai.status")}>
              <Select
                allowClear
                data-testid="filter-status"
                placeholder={t("ai.status")}
                options={INVOCATION_STATUSES.map((status) => ({
                  value: status,
                  label: t(`ai.invocationStatus.${status}`, {
                    defaultValue: status,
                  }),
                }))}
              />
            </Form.Item>
            <Form.Item name="range" label={t("ai.dateRange")}>
              <DatePicker.RangePicker
                data-testid="filter-range"
                allowClear={false}
                style={{ width: "100%" }}
              />
            </Form.Item>
            <div className="fa-ai-filter-actions">
              <Button
                onClick={() => {
                  const range = defaultRange();
                  const next = toApiFilter(
                    { range },
                    { page: 1, pageSize: filter.pageSize ?? 20 },
                  );
                  form.setFieldsValue({
                    route: undefined,
                    status: undefined,
                    operation: undefined,
                    range,
                  });
                  setFilter(next);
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
      </AiSection>

      <div data-testid="invocation-filter-key" hidden>
        {JSON.stringify(adminQueryKeys.ai.invocations(filter))}
      </div>

      <Row gutter={[12, 12]} data-testid="invocations-stats">
        {[
          {
            key: "matched",
            label: t("ai.invocationsMatched"),
            value: formatTokenCount(matchedTotal),
          },
          {
            key: "calls",
            label: t("ai.totalCalls"),
            value: formatTokenCount(totals.invocations),
          },
          {
            key: "errors",
            label: t("ai.totalErrors"),
            value: formatTokenCount(totals.errors),
          },
          {
            key: "errorRate",
            label: t("ai.errorRate"),
            value: `${(errBps / 100).toFixed(1)}%`,
          },
          {
            key: "cost",
            label: t("ai.totalCost"),
            value: formatCostMicros(totals.cost),
          },
          {
            key: "avgCost",
            label: t("ai.avgCostPerCall"),
            value: formatCostMicros(avgCost),
          },
          {
            key: "tokens",
            label: t("ai.totalTokens"),
            value: formatTokenCount(totalTokens),
          },
          {
            key: "avgTokens",
            label: t("ai.avgTokensPerCall"),
            value: formatTokenCount(avgTokens),
          },
        ].map((item) => (
          <Col key={item.key} xs={12} md={8} xl={6}>
            <Card size="small">
              <Statistic title={item.label} value={item.value} />
            </Card>
          </Col>
        ))}
      </Row>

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
            current: filter.page ?? 1,
            pageSize: filter.pageSize ?? 20,
            total: listQuery.data?.total ?? 0,
            onChange: (page, pageSize) =>
              setFilter((previous) => ({
                ...previous,
                page,
                pageSize,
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
              render: (value: string) => routeLabel(value, routes),
            },
            {
              title: t("ai.operation"),
              dataIndex: "operation",
              onCell: responsiveTableCell(t("ai.operation")),
              render: (value: string) => <AiOperationTag operation={value} />,
            },
            {
              title: t("ai.deployment"),
              dataIndex: "deployment_id",
              onCell: responsiveTableCell(t("ai.deployment")),
              render: (value?: string | null) =>
                value ? modelAlias.get(value) ?? value : "—",
            },
            {
              title: t("ai.latencyMs"),
              dataIndex: "latency_ms",
              onCell: responsiveTableCell(t("ai.latencyMs")),
              render: (value?: number | null) =>
                value == null ? "—" : `${value} ${t("ai.milliseconds")}`,
            },
            {
              title: t("ai.totalCost"),
              key: "cost",
              onCell: responsiveTableCell(t("ai.totalCost")),
              render: (_: unknown, row: AiInvocationView) =>
                formatCostMicros(row.usage?.cost_micros ?? row.cost_micros),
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
              title: t("common.operations"),
              key: "actions",
              onCell: responsiveTableCell(t("common.operations")),
              render: (_: unknown, row: AiInvocationView) => (
                <Button
                  type="link"
                  size="small"
                  onClick={() => setDetail(row)}
                >
                  {t("common.view")}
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
        size={DIALOG_WIDTHS.detailDrawer}
        destroyOnHidden
      >
        {detail ? (
          <Space orientation="vertical" style={{ width: "100%" }} size="large">
            {detail.outcome_unknown ? (
              <Alert
                type="warning"
                showIcon
                data-testid="detail-outcome-unknown"
                title={t("ai.outcomeUnknown")}
                description={t("ai.overviewSafetyRules")}
              />
            ) : null}
            <div className="fa-ai-detail-summary">
              <div className="fa-ai-detail-stat">
                <span>{t("ai.requestId")}</span>
                <strong>
                  <AiCodeValue>{detail.request_id}</AiCodeValue>
                </strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.routeKey")}</span>
                <strong>{routeLabel(detail.route, routes)}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.operation")}</span>
                <strong>
                  <AiOperationTag operation={detail.operation} />
                </strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.status")}</span>
                <strong>
                  <AiStatusTag status={detail.status} />
                </strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.errorCode")}</span>
                <strong>{detail.error_code ?? "—"}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.finishReason")}</span>
                <strong>{detail.finish_reason ?? "—"}</strong>
              </div>
              {tenantUi.mode === "required" ? (
                <div className="fa-ai-detail-stat">
                  <span>{t("ai.tenantId")}</span>
                  <strong>{detail.tenant_id ?? "—"}</strong>
                </div>
              ) : null}
              <div className="fa-ai-detail-stat">
                <span>{t("ai.deployment")}</span>
                <strong>
                  {detail.deployment_id
                    ? modelAlias.get(detail.deployment_id) ?? detail.deployment_id
                    : "—"}
                </strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.controlPlaneVersion")}</span>
                <strong data-testid="detail-cp-version">
                  {detail.control_plane_version ?? "—"}
                </strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.routeVersion")}</span>
                <strong>{detail.route_version ?? "—"}</strong>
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
                <span>{t("ai.latencyMs")}</span>
                <strong>
                  {detail.latency_ms == null
                    ? "—"
                    : `${detail.latency_ms} ${t("ai.milliseconds")}`}
                </strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.createdAt")}</span>
                <strong>{detail.created_at || "—"}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.finishedAt")}</span>
                <strong>{finishedAt(detail)}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.inputTokens")}</span>
                <strong>{formatTokenCount(detail.usage?.input_tokens)}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.outputTokens")}</span>
                <strong>{formatTokenCount(detail.usage?.output_tokens)}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.mediaUnits")}</span>
                <strong>{formatTokenCount(detail.usage?.media_units)}</strong>
              </div>
              <div className="fa-ai-detail-stat">
                <span>{t("ai.totalCost")}</span>
                <strong>
                  {formatCostMicros(
                    detail.usage?.cost_micros ?? detail.cost_micros,
                  )}
                </strong>
              </div>
            </div>

            <AiSection
              title={t("ai.promptSnapshot")}
              description={t("ai.promptSnapshotHint")}
            >
              {detail.prompt_snapshot?.key ? (
                <div className="fa-ai-detail-summary">
                  <div className="fa-ai-detail-stat">
                    <span>{t("ai.promptKey")}</span>
                    <strong>
                      <AiCodeValue>{detail.prompt_snapshot.key}</AiCodeValue>
                    </strong>
                  </div>
                  <div className="fa-ai-detail-stat">
                    <span>{t("ai.version")}</span>
                    <strong>{detail.prompt_snapshot.version ?? "—"}</strong>
                  </div>
                  <div className="fa-ai-detail-stat">
                    <span>{t("ai.contentHash")}</span>
                    <strong>
                      {detail.prompt_snapshot.content_hash ? (
                        <AiCodeValue>
                          {detail.prompt_snapshot.content_hash}
                        </AiCodeValue>
                      ) : (
                        "—"
                      )}
                    </strong>
                  </div>
                </div>
              ) : (
                <Typography.Text type="secondary">—</Typography.Text>
              )}
            </AiSection>

            <AiSection
              title={t("ai.sectionAttempts")}
              description={t("ai.sectionAttemptsHint")}
            >
              {detail.attempts?.length ? (
                <div className="fa-ai-attempt-list">
                  {detail.attempts.map((attempt) => (
                    <div
                      key={`${attempt.index}-${attempt.deployment_id}`}
                      className="fa-ai-attempt"
                    >
                      <div className="fa-ai-attempt-index">
                        {attempt.index + 1}
                      </div>
                      <div className="fa-ai-attempt-body">
                        <div className="fa-ai-attempt-head">
                          <Typography.Text strong>
                            {modelAlias.get(attempt.deployment_id) ??
                              attempt.deployment_id}
                          </Typography.Text>
                          <AiStatusTag status={attempt.status} />
                          <Typography.Text type="secondary">
                            {attempt.latency_ms ?? "—"} {t("ai.milliseconds")}
                          </Typography.Text>
                        </div>
                        <div className="fa-ai-detail-summary">
                          <div className="fa-ai-detail-stat">
                            <span>{t("ai.credential")}</span>
                            <strong>
                              {attempt.credential_id ? (
                                <AiCodeValue>
                                  {attempt.credential_id}
                                </AiCodeValue>
                              ) : (
                                "—"
                              )}
                            </strong>
                          </div>
                          <div className="fa-ai-detail-stat">
                            <span>{t("ai.admissionScope")}</span>
                            <strong>{attempt.admission_scope || "—"}</strong>
                          </div>
                          <div className="fa-ai-detail-stat">
                            <span>{t("ai.admissionDecision")}</span>
                            <strong>
                              {attempt.admission_decision || "—"}
                            </strong>
                          </div>
                          <div className="fa-ai-detail-stat">
                            <span>{t("ai.rateDelayedMs")}</span>
                            <strong>{attempt.rate_delayed_ms ?? 0}</strong>
                          </div>
                        </div>
                        {attempt.error_code ? (
                          <p data-testid="attempt-error">{attempt.error_code}</p>
                        ) : null}
                        {attempt.outcome_unknown ? (
                          <AiStatusTag status="outcome_unknown" />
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
