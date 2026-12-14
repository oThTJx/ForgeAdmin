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
  DatePicker,
  Form,
  Row,
  Segmented,
  Select,
  Statistic,
  Table,
  theme,
  Typography,
} from "antd";
import type { Dayjs } from "dayjs";
import dayjs from "dayjs";
import { useMemo, useState } from "react";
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
import { formatCostMicros, formatTokenCount } from "../presentation";
import type { AiUsageFilter } from "../types";

type UsageMetric = "cost" | "calls" | "input" | "output" | "errors";

type FilterForm = {
  group_by?: AiUsageFilter["group_by"];
  route?: string;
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

function toApiFilter(values: FilterForm): AiUsageFilter {
  const range = values.range ?? defaultRange();
  return {
    group_by: values.group_by ?? "day",
    route: values.route || undefined,
    from: range[0].format("YYYY-MM-DD"),
    to: range[1].format("YYYY-MM-DD"),
  };
}

function errorRateBps(errors: number, invocations: number): number {
  if (invocations <= 0) return 0;
  return Math.round((errors * 10_000) / invocations);
}

export default function UsagePage() {
  const { t } = useTranslation();
  const { token } = theme.useToken();
  const [filter, setFilter] = useState<AiUsageFilter>(() =>
    toApiFilter({ group_by: "day", range: defaultRange() }),
  );
  const [metric, setMetric] = useState<UsageMetric>("cost");
  const [form] = Form.useForm<FilterForm>();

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

  const connectionsQuery = useQuery({
    queryKey: adminQueryKeys.ai.connections(),
    queryFn: async () => {
      const response = await aiAdminApi.listConnections();
      return response.items;
    },
    ...queryPolicy.reference,
  });

  const rows = usageQuery.data?.items ?? [];
  const source = usageQuery.data?.source ?? "invocation";
  const sourceLabel =
    source === "mixed"
      ? t("ai.usageSourceMixed")
      : source === "daily_rollup"
        ? t("ai.usageSourceDaily")
        : t("ai.usageSourceInvocation");

  const routes = routesQuery.data ?? [];
  const modelAlias = useMemo(() => {
    const map = new Map<string, string>();
    for (const model of modelsQuery.data ?? []) {
      map.set(model.id, model.alias || model.id);
    }
    return map;
  }, [modelsQuery.data]);
  const connectionName = useMemo(() => {
    const map = new Map<string, string>();
    for (const connection of connectionsQuery.data ?? []) {
      map.set(connection.id, connection.display_name || connection.id);
    }
    return map;
  }, [connectionsQuery.data]);

  const bucketLabel = (bucket?: string | null) => {
    if (!bucket) return "—";
    if (filter.group_by === "route") {
      const route = routes.find((item) => item.key === bucket);
      return route ? `${route.display_name} · ${bucket}` : bucket;
    }
    if (filter.group_by === "model") {
      return modelAlias.get(bucket) ?? bucket;
    }
    if (filter.group_by === "provider") {
      return connectionName.get(bucket) ?? bucket;
    }
    return bucket;
  };

  const applyRange = (days: number) => {
    const range: [Dayjs, Dayjs] = [
      dayjs(isoDay(-(days - 1))),
      dayjs(isoDay(0)),
    ];
    const next = toApiFilter({
      group_by: filter.group_by,
      route: filter.route,
      range,
    });
    form.setFieldsValue({
      group_by: next.group_by,
      route: next.route,
      range,
    });
    setFilter(next);
  };

  const totals = rows.reduce<{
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

  const chartMetric = {
    cost: {
      dataKey: "cost_micros",
      label: t("ai.totalCost"),
      format: formatCostMicros,
    },
    calls: {
      dataKey: "invocations",
      label: t("ai.totalCalls"),
      format: formatTokenCount,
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
    errors: {
      dataKey: "errors",
      label: t("ai.totalErrors"),
      format: formatTokenCount,
    },
  }[metric];

  const chartRows = rows.map((row) => ({
    ...row,
    errors: row.errors ?? 0,
    bucket_label: bucketLabel(row.bucket),
  }));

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
            {t("common.refresh")}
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
          initialValues={{
            group_by: filter.group_by ?? "day",
            route: filter.route,
            range: defaultRange(),
          }}
          onFinish={(values) => setFilter(toApiFilter(values))}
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
              <Select
                allowClear
                showSearch
                optionFilterProp="label"
                data-testid="usage-filter-route"
                placeholder={t("ai.selectRoute")}
                options={routes.map((route) => ({
                  value: route.key,
                  label: `${route.display_name} · ${route.key}`,
                }))}
              />
            </Form.Item>
            <Form.Item name="range" label={t("ai.dateRange")}>
              <DatePicker.RangePicker
                data-testid="usage-filter-range"
                allowClear={false}
                style={{ width: "100%" }}
              />
            </Form.Item>
            <div className="fa-ai-filter-actions">
              <Button
                onClick={() => {
                  const range = defaultRange();
                  const next = toApiFilter({ group_by: "day", range });
                  form.setFieldsValue({
                    group_by: "day",
                    route: undefined,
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

      <div data-testid="usage-filter-key" hidden>
        {JSON.stringify(adminQueryKeys.ai.usage(filter))}
      </div>

      <Row gutter={[12, 12]}>
        {[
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
          {
            key: "input",
            label: t("ai.totalInput"),
            value: formatTokenCount(totals.input),
          },
          {
            key: "output",
            label: t("ai.totalOutput"),
            value: formatTokenCount(totals.output),
          },
          {
            key: "media",
            label: t("ai.mediaTotal"),
            value: formatTokenCount(totals.media),
          },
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
          description={t("ai.usageChartHint")}
          extra={
            <Segmented
              aria-label={t("ai.usageMetric")}
              value={metric}
              block
              options={[
                { value: "cost", label: t("ai.totalCost") },
                { value: "calls", label: t("ai.totalCalls") },
                { value: "errors", label: t("ai.totalErrors") },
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
              <BarChart
                data={chartRows}
                margin={{ top: 12, right: 12, left: -12, bottom: 0 }}
              >
                <CartesianGrid
                  vertical={false}
                  stroke={token.colorBorderSecondary}
                  strokeDasharray="2 7"
                />
                <XAxis
                  dataKey="bucket_label"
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
              render: (_, row) => bucketLabel(row.bucket),
            },
            {
              title: t("ai.invocationsCount"),
              dataIndex: "invocations",
              onCell: responsiveTableCell(t("ai.invocationsCount")),
              render: (value?: number) => formatTokenCount(value),
            },
            {
              title: t("ai.totalErrors"),
              dataIndex: "errors",
              onCell: responsiveTableCell(t("ai.totalErrors")),
              render: (value?: number) => formatTokenCount(value ?? 0),
            },
            {
              title: t("ai.errorRate"),
              key: "error_rate",
              onCell: responsiveTableCell(t("ai.errorRate")),
              render: (_: unknown, row) =>
                `${(errorRateBps(row.errors ?? 0, row.invocations) / 100).toFixed(1)}%`,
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
              title: t("ai.avgCostPerCall"),
              key: "avg_cost",
              onCell: responsiveTableCell(t("ai.avgCostPerCall")),
              render: (_: unknown, row) =>
                formatCostMicros(
                  row.invocations > 0
                    ? Math.round(row.cost_micros / row.invocations)
                    : 0,
                ),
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
