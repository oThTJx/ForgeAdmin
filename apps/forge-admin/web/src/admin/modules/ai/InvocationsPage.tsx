import { ReloadOutlined } from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/admin";
import { adminQueryKeys } from "@/admin/query/keys";
import { queryPolicy } from "@/admin/query/policies";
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
import { AdminPage } from "@/components/AdminPage";
import { aiAdminApi } from "./api";
import { containsSecretMaterial } from "./usageAggregate";
import type { AiInvocationFilter, AiInvocationView } from "./types";

const DEFAULT_FILTER: AiInvocationFilter = {
  limit: 20,
  offset: 0,
  sort: "created_at_desc",
};

export function InvocationsPage() {
  const { t } = useTranslation();
  const [filter, setFilter] = useState<AiInvocationFilter>(DEFAULT_FILTER);
  const [detail, setDetail] = useState<AiInvocationView | null>(null);

  const listQuery = useQuery({
    queryKey: adminQueryKeys.ai.invocations(filter),
    queryFn: async () => {
      const res = await aiAdminApi.listInvocations(filter);
      return {
        items: (res.items ?? []) as AiInvocationView[],
        total: Number(res.total ?? res.items?.length ?? 0),
      };
    },
    ...queryPolicy.page,
  });

  const rows = listQuery.data?.items ?? [];
  const leaked = containsSecretMaterial(listQuery.data) || containsSecretMaterial(detail);

  return (
    <AdminPage
      title={t("ai.invocationsTitle")}
      subtitle={t("ai.invocationsHint")}
      extra={
        <Button
          icon={<ReloadOutlined />}
          onClick={() => void listQuery.refetch()}
          loading={listQuery.isFetching}
        >
          {t("ai.refresh")}
        </Button>
      }
    >
      {leaked ? (
        <Alert type="error" showIcon message={t("ai.secretLeak")} style={{ marginBottom: 16 }} />
      ) : null}
      <Form
        layout="inline"
        style={{ marginBottom: 16 }}
        onFinish={(values) =>
          setFilter((prev) => ({
            ...prev,
            ...values,
            outcome_unknown: values.outcome_unknown ? true : undefined,
            limit: prev.limit ?? 20,
            offset: 0,
            sort: values.sort ?? prev.sort,
          }))
        }
        initialValues={filter}
      >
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
          <Input data-testid="filter-from" allowClear placeholder="ISO" />
        </Form.Item>
        <Form.Item name="to" label={t("ai.to")}>
          <Input data-testid="filter-to" allowClear placeholder="ISO" />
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
            style={{ width: 180 }}
            options={[
              { value: "created_at_desc", label: "created_at desc" },
              { value: "created_at_asc", label: "created_at asc" },
            ]}
          />
        </Form.Item>
        <Form.Item name="limit" label={t("ai.limit")} hidden>
          <Input />
        </Form.Item>
        <Form.Item name="offset" label={t("ai.offset")} hidden>
          <Input />
        </Form.Item>
        <Button type="primary" htmlType="submit">
          {t("ai.applyFilters")}
        </Button>
      </Form>

      <div data-testid="invocation-filter-key" hidden>
        {JSON.stringify(adminQueryKeys.ai.invocations(filter))}
      </div>

      <Table
        rowKey="id"
        loading={listQuery.isFetching}
        dataSource={rows}
        pagination={{
          current: Math.floor((filter.offset ?? 0) / (filter.limit ?? 20)) + 1,
          pageSize: filter.limit ?? 20,
          total: listQuery.data?.total ?? 0,
          onChange: (page, pageSize) =>
            setFilter((prev) => ({
              ...prev,
              limit: pageSize,
              offset: (page - 1) * pageSize,
            })),
        }}
        columns={[
          {
            title: "ID",
            dataIndex: "id",
            render: (v: string) => <Typography.Text code>{v}</Typography.Text>,
          },
          {
            title: t("ai.routeKey"),
            dataIndex: "route",
            render: (v: string) => <Typography.Text code>{v}</Typography.Text>,
          },
          { title: t("ai.operation"), dataIndex: "operation" },
          { title: t("ai.provider"), dataIndex: "provider", render: (v?: string) => v ?? "—" },
          { title: t("ai.status"), dataIndex: "status" },
          {
            title: t("ai.outcomeUnknown"),
            dataIndex: "outcome_unknown",
            render: (v?: boolean) =>
              v ? (
                <Tag color="orange" data-testid="outcome-unknown-tag">
                  {t("ai.outcomeUnknown")}
                </Tag>
              ) : (
                "—"
              ),
          },
          {
            title: t("ai.actions"),
            key: "actions",
            render: (_: unknown, row: AiInvocationView) => (
              <Button size="small" onClick={() => setDetail(row)}>
                {t("ai.open")}
              </Button>
            ),
          },
        ]}
      />

      <Drawer
        title={detail ? `${t("ai.invocationsTitle")}: ${detail.id}` : ""}
        open={Boolean(detail)}
        onClose={() => setDetail(null)}
        width={DIALOG_WIDTHS.detailDrawer}
        destroyOnHidden
      >
        {detail ? (
          <Space direction="vertical" style={{ width: "100%" }} size="middle">
            <Typography.Paragraph>
              {t("ai.controlPlaneVersion")}:{" "}
              <span data-testid="detail-cp-version">{detail.control_plane_version ?? "—"}</span>
            </Typography.Paragraph>
            <Typography.Paragraph>
              {t("ai.admissionDecision")}:{" "}
              <span data-testid="detail-admission">{detail.admission_decision ?? "—"}</span>
            </Typography.Paragraph>
            <Typography.Paragraph>
              {t("ai.rateDelayedMs")}:{" "}
              <span data-testid="detail-rate-delayed">{detail.rate_delayed_ms ?? 0}</span>
            </Typography.Paragraph>
            {detail.outcome_unknown ? (
              <Tag color="orange" data-testid="detail-outcome-unknown">
                {t("ai.outcomeUnknown")}
              </Tag>
            ) : null}
            <Typography.Title level={5}>{t("ai.attempts")}</Typography.Title>
            <Table
              rowKey={(r) => `${r.index}-${r.deployment_id}`}
              size="small"
              pagination={false}
              dataSource={detail.attempts ?? []}
              columns={[
                { title: "#", dataIndex: "index" },
                { title: t("ai.deployment"), dataIndex: "deployment_id" },
                { title: t("ai.status"), dataIndex: "status" },
                { title: t("ai.errorCode"), dataIndex: "error_code", render: (v) => v ?? "—" },
                {
                  title: t("ai.errorMessage"),
                  dataIndex: "error_message",
                  render: (v?: string | null) => (
                    <span data-testid="attempt-error">{v ?? "—"}</span>
                  ),
                },
                {
                  title: t("ai.latencyMs"),
                  dataIndex: "latency_ms",
                  render: (v?: number | null) => v ?? "—",
                },
              ]}
            />
          </Space>
        ) : null}
      </Drawer>
    </AdminPage>
  );
}
