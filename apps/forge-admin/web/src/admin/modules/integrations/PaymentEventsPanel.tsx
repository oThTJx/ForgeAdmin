import { ReloadOutlined } from "@ant-design/icons";
import {
  App,
  Button,
  Descriptions,
  Drawer,
  Popconfirm,
  Select,
  Space,
  Table,
  Tag,
  Typography,
} from "antd";
import type { ColumnsType } from "antd/es/table";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { formatUnix } from "@/admin";
import { adminQueryKeys } from "@/admin/query/keys";
import { adminApi } from "@/forge-client";
import { tableLoading } from "@/shell/table-loading";
import { useAsyncResource } from "@/shell/use-async-resource";

export type PaymentEventRow = {
  provider: string;
  event_id: string;
  summary: string;
  status: string;
  out_trade_no?: string | null;
  amount_cents?: number | null;
  trade_state?: string | null;
  enqueue_error?: string | null;
  created_at_unix: number;
};

const REDRIVEABLE = new Set(["claimed", "enqueue_failed"]);

export function PaymentEventsPanel({ allowWrite }: { allowWrite: boolean }) {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [status, setStatus] = useState<string>();
  const [provider, setProvider] = useState<string>();
  const [selected, setSelected] = useState<PaymentEventRow | null>(null);
  const start = (page - 1) * pageSize;
  const resource = useAsyncResource(
    adminQueryKeys.integrations.paymentEvents({
      start,
      limit: pageSize,
      status,
      provider,
    }),
    useCallback(
      () =>
        adminApi.integrations.paymentEvents({
          start,
          limit: pageSize,
          status,
          provider,
        }),
      [pageSize, provider, start, status],
    ),
    { data: [] as PaymentEventRow[], total: 0 },
    { onError: (text) => message.error(text) },
  );
  const rows = resource.data.data ?? [];

  const redrive = async (row: PaymentEventRow) => {
    try {
      await adminApi.integrations.redrivePaymentEvent(row.provider, row.event_id);
      message.success(t("integrations.redriveOk"));
      setSelected(null);
      await resource.reload();
    } catch (error) {
      message.error(error instanceof Error ? error.message : String(error));
    }
  };

  const statusLabel = (value: string) =>
    t(`integrations.paymentStatus.${value}`, { defaultValue: value });

  const columns: ColumnsType<PaymentEventRow> = [
    {
      title: t("integrations.provider"),
      dataIndex: "provider",
      width: 140,
      render: (value: string) => <code>{value}</code>,
    },
    {
      title: t("integrations.eventId"),
      dataIndex: "event_id",
      ellipsis: true,
      render: (value: string) => <Typography.Text copyable>{value}</Typography.Text>,
    },
    {
      title: t("integrations.eventStatus"),
      dataIndex: "status",
      width: 140,
      render: (value: string) => (
        <Tag
          color={
            value === "enqueued"
              ? "success"
              : value === "enqueue_failed"
                ? "error"
                : value === "ignored"
                  ? "default"
                  : "processing"
          }
        >
          {statusLabel(value)}
        </Tag>
      ),
    },
    {
      title: t("integrations.outTradeNo"),
      dataIndex: "out_trade_no",
      ellipsis: true,
      render: (value?: string | null) => value || "-",
    },
    {
      title: t("integrations.amount"),
      dataIndex: "amount_cents",
      width: 130,
      align: "right",
      render: (value?: number | null) =>
        value == null
          ? "-"
          : new Intl.NumberFormat(i18n.language, {
              style: "currency",
              currency: "CNY",
            }).format(value / 100),
    },
    {
      title: t("integrations.receivedAt"),
      dataIndex: "created_at_unix",
      width: 170,
      render: (value: number) =>
        formatUnix(value, i18n.language === "zh-CN" ? "zh-CN" : "en-US"),
    },
    {
      title: t("common.operations"),
      key: "operations",
      width: 120,
      render: (_, row) => (
        <Button type="link" onClick={() => setSelected(row)}>
          {t("integrations.inspect")}
        </Button>
      ),
    },
  ];

  return (
    <section className="fa-payment-events" aria-labelledby="payment-events-title">
      <div className="fa-payment-events-header">
        <div>
          <h2 id="payment-events-title">{t("integrations.paymentEventsTitle")}</h2>
          <p>{t("integrations.paymentEventsHint")}</p>
        </div>
        <Button
          icon={<ReloadOutlined />}
          onClick={() => void resource.reload()}
          loading={resource.loading}
        >
          {t("common.refresh")}
        </Button>
      </div>
      <div className="fa-payment-events-filters">
        <Select
          allowClear
          value={provider}
          placeholder={t("integrations.allProviders")}
          options={[
            { value: "wechat_pay", label: t("integrations.providerNames.wechat_pay") },
            { value: "alipay", label: t("integrations.providerNames.alipay") },
          ]}
          onChange={(value) => {
            setProvider(value);
            setPage(1);
          }}
        />
        <Select
          allowClear
          value={status}
          placeholder={t("integrations.allStatuses")}
          options={["claimed", "enqueued", "enqueue_failed", "ignored"].map(
            (value) => ({ value, label: statusLabel(value) }),
          )}
          onChange={(value) => {
            setStatus(value);
            setPage(1);
          }}
        />
      </div>
      <Table<PaymentEventRow>
        rowKey={(row) => `${row.provider}:${row.event_id}`}
        size="middle"
        loading={tableLoading(resource.loading)}
        dataSource={rows}
        columns={columns}
        scroll={{ x: 980 }}
        pagination={{
          current: page,
          pageSize,
          total: resource.data.total ?? 0,
          showSizeChanger: true,
          showTotal: (total) => t("common.total", { total }),
          onChange: (nextPage, nextSize) => {
            setPage(nextSize === pageSize ? nextPage : 1);
            setPageSize(nextSize);
          },
        }}
        locale={{ emptyText: t("integrations.paymentEventsEmpty") }}
      />

      <Drawer
        open={selected != null}
        width={520}
        title={t("integrations.paymentEventDetail")}
        onClose={() => setSelected(null)}
        extra={
          selected && allowWrite && REDRIVEABLE.has(selected.status) ? (
            <Popconfirm
              title={t("integrations.redriveTitle")}
              description={t("integrations.redriveBody")}
              okText={t("integrations.redrive")}
              onConfirm={() => selected && redrive(selected)}
            >
              <Button type="primary">{t("integrations.redrive")}</Button>
            </Popconfirm>
          ) : null
        }
      >
        {selected ? (
          <Space direction="vertical" size="large" style={{ width: "100%" }}>
            {selected.enqueue_error ? (
              <div className="fa-payment-event-error" role="alert">
                <strong>{t("integrations.enqueueError")}</strong>
                <p>{selected.enqueue_error}</p>
              </div>
            ) : null}
            <Descriptions
              column={1}
              bordered
              items={[
                { key: "provider", label: t("integrations.provider"), children: selected.provider },
                {
                  key: "event",
                  label: t("integrations.eventId"),
                  children: <Typography.Text copyable>{selected.event_id}</Typography.Text>,
                },
                {
                  key: "status",
                  label: t("integrations.eventStatus"),
                  children: statusLabel(selected.status),
                },
                {
                  key: "trade",
                  label: t("integrations.outTradeNo"),
                  children: selected.out_trade_no || "-",
                },
                {
                  key: "trade_state",
                  label: t("integrations.tradeState"),
                  children: selected.trade_state || "-",
                },
                {
                  key: "amount",
                  label: t("integrations.amount"),
                  children:
                    selected.amount_cents == null
                      ? "-"
                      : `${selected.amount_cents} ${t("integrations.cents")}`,
                },
                {
                  key: "created",
                  label: t("integrations.receivedAt"),
                  children: formatUnix(
                    selected.created_at_unix,
                    i18n.language === "zh-CN" ? "zh-CN" : "en-US",
                  ),
                },
                {
                  key: "summary",
                  label: t("integrations.eventSummary"),
                  children: <pre className="fa-payment-event-summary">{selected.summary || "-"}</pre>,
                },
              ]}
            />
          </Space>
        ) : null}
      </Drawer>
    </section>
  );
}
