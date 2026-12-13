import { ReloadOutlined } from "@ant-design/icons";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { AdminPage } from "@/ui/AdminPage";
import { responsiveTableCell } from "@/ui/responsiveTableCell";
import { useQuery } from "@tanstack/react-query";
import {
  Button,
  Card,
  Col,
  Form,
  Input,
  Row,
  Segmented,
  Select,
  Statistic,
  Table,
  theme,
  Typography,
} from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Bar,
  BarChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip as ChartTooltip,
  XAxis,
  YAxis,
} from "recharts";
import {
  AiEmptyState,
  AiFilterGrid,
  AiPageToolbar,
  AiSection,
} from "../AiUi";
import { aiAdminApi } from "../api";
import {
  formatCostMicros,
  formatTokenCount,
} from "../presentation";
import type { AiUsageFilter } from "../types";

type UsageMetric = "cost" | "input" | "output";

function isoDay(offsetDays: number): string {
  const date = new Date();
  date.setUTCDate(date.getUTCDate() + offsetDays);
  return date.toISOString().slice(0, 10);
}

export default function UsagePage() {
  const { t } = useTranslation();
  const { token } = theme.useToken();
  const [filter, setFilter] = useState<AiUsageFilter>({
    group_by: "day",
    from: isoDay(-6),
    to: isoDay(0),
  });
  const [metric, setMetric] = useState<UsageMetric>("cost");
  const [form] = Form.useForm<AiUsageFilter>();

  const usageQuery = useQuery({
    queryKey: adminQueryKeys.ai.usage(filter),
    queryFn: async () => {
      const response = await aiAdminApi.listUsage(filter);
      return {
        items: response.items,
        source: response.source,
      };
    },
    ...queryPolicy.page,
  });

  const rows = usageQuery.data?.items ?? [];
  const source = usageQuery.data?.source ?? "invocation";
  const sourceLabel =
    source === "mixed"
      ? t("ai.usageSourceMixed")
      : source === "daily_rollup"
        ? t("ai.usageSourceDaily")
        : t("ai.usageSourceInvocation");

  const applyRange = (days: number) => {
    const next = {
      ...filter,
      from: isoDay(-(days - 1)),
      to: isoDay(0),
    };
    setFilter(next);
    form.setFieldsValue(next);
  };
  const totals = rows.reduce<{
    invocations: number;
    input: number;
    output: number;
    cost: number;
    media: number;
  }>(
    (sum, row) => ({
      invocations: sum.invocations + row.invocations,
      input: sum.input + row.input_tokens,
      output: sum.output + row.output_tokens,
      cost: sum.cost + row.cost_micros,
      media: sum.media + row.media_units,
    }),
    { invocations: 0, input: 0, output: 0, cost: 0, media: 0 },
  );
  const chartMetric = {
    cost: {
      dataKey: "cost_micros",
      label: t("ai.totalCost"),
      format: formatCostMicros,
    },
    input: {
      dataKey: "input_tokens",
      label: t("ai.totalInput"),
      format: formatTokenCount,
    },
    output: {
      dataKey: "output_tokens",
      label: t("ai.totalOutput"),
      format: formatTokenCount,
    },
  }[metric];

  return (
    <AdminPage
      className="fa-ai-page"
      title={t("ai.usageTitle")}
      subtitle={t("ai.usageHint")}
      extra={
        <AiPageToolbar>
          <Button onClick={() => applyRange(7)}>{t("ai.usageRange7d")}</Button>
          <Button onClick={() => applyRange(30)}>{t("ai.usageRange30d")}</Button>
          <Button
            icon={<ReloadOutlined />}
            onClick={() => void usageQuery.refetch()}
            loading={usageQuery.isFetching}
          >
            {t("ai.refresh")}
          </Button>
        </AiPageToolbar>
      }
    >
      <Typography.Paragraph type="secondary" data-testid="usage-source">
        {t("ai.usageSource")}: {sourceLabel}
      </Typography.Paragraph>
      <AiSection title={t("ai.filterResults")}>
        <Form
          form={form}
          layout="vertical"
          initialValues={filter}
          onFinish={(values) => setFilter({ ...filter, ...values })}
          requiredMark="optional"
        >
          <AiFilterGrid>
            <Form.Item name="group_by" label={t("ai.groupBy")}>
              <Select
                options={[
                  { value: "day", label: t("ai.groupDay") },
                  { value: "route", label: t("ai.groupRoute") },
                  { value: "model", label: t("ai.groupModel") },
                  { value: "provider", label: t("ai.groupProvider") },
                ]}
              />
            </Form.Item>
            <Form.Item name="route" label={t("ai.routeKey")}>
              <Input allowClear />
            </Form.Item>
            <Form.Item name="tenant_id" label={t("ai.tenantId")}>
              <Input allowClear />
            </Form.Item>
            <Form.Item name="from" label={t("ai.from")}>
              <Input allowClear placeholder="ISO 8601" />
            </Form.Item>
            <Form.Item name="to" label={t("ai.to")}>
              <Input allowClear placeholder="ISO 8601" />
            </Form.Item>
            <div className="fa-ai-filter-actions">
              <Button
                onClick={() => {
                  const next: AiUsageFilter = {
                    group_by: "day",
                    from: isoDay(-6),
                    to: isoDay(0),
                  };
                  form.setFieldsValue(next);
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

      <div data-testid="usage-filter-key" hidden>
        {JSON.stringify(adminQueryKeys.ai.usage(filter))}
      </div>

      <Row gutter={[12, 12]}>
        {[
          { key: "calls", label: t("ai.totalCalls"), value: formatTokenCount(totals.invocations) },
          { key: "cost", label: t("ai.totalCost"), value: formatCostMicros(totals.cost) },
          { key: "input", label: t("ai.totalInput"), value: formatTokenCount(totals.input) },
          { key: "output", label: t("ai.totalOutput"), value: formatTokenCount(totals.output) },
          { key: "media", label: t("ai.mediaTotal"), value: formatTokenCount(totals.media) },
        ].map((item) => (
          <Col key={item.key} xs={12} md={8} xl={4}>
            <Card size="small">
              <Statistic title={item.label} value={item.value} />
            </Card>
          </Col>
        ))}
      </Row>

      {rows.length === 0 && !usageQuery.isLoading ? (
        <AiEmptyState
          title={t("ai.emptyUsageTitle")}
          description={t("ai.emptyUsageBody")}
        />
      ) : (
        <AiSection
          title={t("ai.usageTitle")}
          description={t("ai.last30Days")}
          extra={
            <Segmented
              aria-label={t("ai.usageMetric")}
              value={metric}
              block
              options={[
                { value: "cost", label: t("ai.totalCost") },
                { value: "input", label: t("ai.totalInput") },
                { value: "output", label: t("ai.totalOutput") },
              ]}
              onChange={(value) => setMetric(value as UsageMetric)}
            />
          }
        >
          <div
            className="fa-ai-usage-chart"
            data-testid="usage-chart"
            data-metric={metric}
          >
            <ResponsiveContainer width="100%" height={240}>
              <BarChart data={rows} margin={{ top: 12, right: 12, left: -12, bottom: 0 }}>
                <CartesianGrid
                  vertical={false}
                  stroke={token.colorBorderSecondary}
                  strokeDasharray="2 7"
                />
                <XAxis
                  dataKey="bucket"
                  axisLine={false}
                  tickLine={false}
                  tick={{ fontSize: 12, fill: token.colorTextTertiary }}
                />
                <YAxis
                  allowDecimals={false}
                  axisLine={false}
                  tickLine={false}
                  tick={{ fontSize: 11, fill: token.colorTextTertiary }}
                  width={40}
                  tickFormatter={chartMetric.format}
                />
                <ChartTooltip
                  formatter={(value) => [
                    chartMetric.format(Number(value)),
                    chartMetric.label,
                  ]}
                />
                <Bar
                  dataKey={chartMetric.dataKey}
                  name={chartMetric.label}
                  fill={token.colorPrimary}
                  radius={[3, 3, 0, 0]}
                />
              </BarChart>
            </ResponsiveContainer>
          </div>
        </AiSection>
      )}

      {rows.length > 0 ? (
        <Table
          className="fa-responsive-table"
          rowKey={(row) => String(row.bucket ?? "unknown")}
          loading={usageQuery.isFetching}
          dataSource={rows}
          columns={[
            {
              title: t("ai.groupBy"),
              onCell: responsiveTableCell(t("ai.groupBy")),
              render: (_, row) => row.bucket ?? "—",
            },
            {
              title: t("ai.invocationsCount"),
              dataIndex: "invocations",
              onCell: responsiveTableCell(t("ai.invocationsCount")),
              render: (value?: number) => formatTokenCount(value),
            },
            {
              title: t("ai.inputTokens"),
              dataIndex: "input_tokens",
              onCell: responsiveTableCell(t("ai.inputTokens")),
              render: (value?: number) => formatTokenCount(value),
            },
            {
              title: t("ai.outputTokens"),
              dataIndex: "output_tokens",
              onCell: responsiveTableCell(t("ai.outputTokens")),
              render: (value?: number) => formatTokenCount(value),
            },
            {
              title: t("ai.totalCost"),
              dataIndex: "cost_micros",
              onCell: responsiveTableCell(t("ai.totalCost")),
              render: (value?: number) => formatCostMicros(value),
            },
            {
              title: t("ai.mediaUnits"),
              dataIndex: "media_units",
              onCell: responsiveTableCell(t("ai.mediaUnits")),
              render: (value?: number) => formatTokenCount(value),
            },
          ]}
        />
      ) : null}
    </AdminPage>
  );
}
