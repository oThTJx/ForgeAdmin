import { ReloadOutlined } from "@ant-design/icons";
import { adminQueryKeys } from "@/admin/query/keys";
import { queryPolicy } from "@/admin/query/policies";
import { useQuery } from "@tanstack/react-query";
import { theme } from "antd";
import {
  Button,
  Form,
  Input,
  Select,
  Space,
  Table,
  Typography,
} from "antd";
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
import { AdminPage } from "@/components/AdminPage";
import { aiAdminApi } from "./api";
import { aggregateUsageFromInvocations, containsSecretMaterial } from "./usageAggregate";
import type { AiInvocationView, AiUsageBucket, AiUsageFilter } from "./types";

export function UsagePage() {
  const { t } = useTranslation();
  const { token } = theme.useToken();
  const [filter, setFilter] = useState<AiUsageFilter>({ group_by: "day" });

  const usageQuery = useQuery({
    queryKey: adminQueryKeys.ai.usage(filter),
    queryFn: async () => {
      const res = await aiAdminApi.listUsage(filter);
      return (res.items ?? []) as AiUsageBucket[];
    },
    ...queryPolicy.page,
  });

  /** Fallback client aggregation when API returns empty — still invocation-level only. */
  const invocationsQuery = useQuery({
    queryKey: adminQueryKeys.ai.invocations({
      route: filter.route,
      tenant_id: filter.tenant_id,
      from: filter.from,
      to: filter.to,
      limit: 500,
    }),
    queryFn: async () => {
      const res = await aiAdminApi.listInvocations({
        route: filter.route,
        tenant_id: filter.tenant_id,
        from: filter.from,
        to: filter.to,
        limit: 500,
      });
      return (res.items ?? []) as AiInvocationView[];
    },
    ...queryPolicy.page,
    enabled: (usageQuery.data?.length ?? 0) === 0,
  });

  const rows = useMemo(() => {
    if ((usageQuery.data?.length ?? 0) > 0) return usageQuery.data ?? [];
    return aggregateUsageFromInvocations(
      invocationsQuery.data ?? [],
      filter.group_by ?? "day",
    );
  }, [usageQuery.data, invocationsQuery.data, filter.group_by]);

  const leaked = containsSecretMaterial(rows);

  return (
    <AdminPage
      title={t("ai.usageTitle")}
      subtitle={t("ai.usageHint")}
      extra={
        <Button
          icon={<ReloadOutlined />}
          onClick={() => void usageQuery.refetch()}
          loading={usageQuery.isFetching}
        >
          {t("ai.refresh")}
        </Button>
      }
    >
      {leaked ? (
        <Typography.Text type="danger">{t("ai.secretLeak")}</Typography.Text>
      ) : null}
      <Form
        layout="inline"
        style={{ marginBottom: 16 }}
        initialValues={filter}
        onFinish={(values) => setFilter({ ...filter, ...values })}
      >
        <Form.Item name="group_by" label={t("ai.groupBy")}>
          <Select
            style={{ width: 140 }}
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
          <Input allowClear />
        </Form.Item>
        <Form.Item name="to" label={t("ai.to")}>
          <Input allowClear />
        </Form.Item>
        <Button type="primary" htmlType="submit">
          {t("ai.applyFilters")}
        </Button>
      </Form>

      <div data-testid="usage-filter-key" hidden>
        {JSON.stringify(adminQueryKeys.ai.usage(filter))}
      </div>

      <Space direction="vertical" style={{ width: "100%" }} size="large">
        <ResponsiveContainer width="100%" height={240}>
          <BarChart data={rows} margin={{ top: 12, right: 12, left: -12, bottom: 0 }}>
            <CartesianGrid
              vertical={false}
              stroke={token.colorBorderSecondary}
              strokeDasharray="2 7"
            />
            <XAxis
              dataKey="group"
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
            />
            <ChartTooltip />
            <Bar dataKey="cost_micros" name={t("ai.costMicros")} fill={token.colorPrimary} />
            <Bar dataKey="input_tokens" name={t("ai.inputTokens")} fill={token.colorText} />
          </BarChart>
        </ResponsiveContainer>

        <Table
          rowKey="key"
          loading={usageQuery.isFetching || invocationsQuery.isFetching}
          dataSource={rows}
          columns={[
            { title: t("ai.groupBy"), dataIndex: "group" },
            { title: t("ai.invocationsCount"), dataIndex: "invocations" },
            { title: t("ai.inputTokens"), dataIndex: "input_tokens" },
            { title: t("ai.outputTokens"), dataIndex: "output_tokens" },
            { title: t("ai.costMicros"), dataIndex: "cost_micros" },
            {
              title: t("ai.mediaUnits"),
              dataIndex: "media_units",
              render: (v?: number) => v ?? 0,
            },
          ]}
        />
      </Space>
    </AdminPage>
  );
}
