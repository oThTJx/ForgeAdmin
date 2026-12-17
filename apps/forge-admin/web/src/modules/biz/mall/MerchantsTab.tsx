import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Alert,
  App,
  Button,
  Card,
  Descriptions,
  Drawer,
  Form,
  Input,
  InputNumber,
  Modal,
  Select,
  Space,
  Table,
  Tag,
} from "antd";
import type { ColumnsType } from "antd/es/table";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/core/auth/identity";
import { formatDateTime } from "@/core/platform/format";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { adminQueryKeys } from "@/core/query/keys";
import { mallApi } from "@/runtime/forge-client";
import type {
  MallLedgerEntry,
  MallMerchant,
  MallMerchantInput,
  MallSettlement,
} from "@/core/http/mall-api";
import { can, money, statusColor, mallStatusLabel, mallStatusOptions } from "./shared";

export function MerchantsTab() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canWrite = can(permissions, "mall.merchant.manage");
  const canSettle = can(permissions, "mall.settlement.manage");

  const [merchantOpen, setMerchantOpen] = useState(false);
  const [merchantForm] = Form.useForm<MallMerchantInput>();
  const [balanceId, setBalanceId] = useState<string | null>(null);
  const [settleMerchant, setSettleMerchant] = useState<MallMerchant | null>(null);
  const [settleForm] = Form.useForm<{
    period_start: string;
    period_end: string;
  }>();

  const merchantsQuery = useQuery({
    queryKey: adminQueryKeys.mall.merchants(),
    queryFn: mallApi.merchants,
  });
  const settlementsQuery = useQuery({
    queryKey: adminQueryKeys.mall.settlements(),
    queryFn: () => mallApi.settlements(),
  });
  const balanceQuery = useQuery({
    queryKey: adminQueryKeys.mall.balance(balanceId ?? ""),
    queryFn: () => mallApi.merchantBalance(balanceId ?? ""),
    enabled: balanceId != null,
  });

  const merchants = merchantsQuery.data?.data ?? [];
  const merchantCurrencies = new Map(merchants.map((row) => [row.id, row.currency]));
  const balanceCurrency = merchantCurrencies.get(balanceId ?? "") ?? "CNY";
  const singleMode = merchantsQuery.data?.mode === "single";
  const settlements = settlementsQuery.data?.data ?? [];

  const invalidate = () =>
    queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() });

  const saveMerchant = useMutation({
    mutationFn: (body: MallMerchantInput) => mallApi.saveMerchant(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setMerchantOpen(false);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const settle = useMutation({
    mutationFn: (body: {
      merchant_id: string;
      period_start: string;
      period_end: string;
    }) => mallApi.settleMerchant(body),
    onSuccess: async () => {
      message.success(t("mall.settled"));
      setSettleMerchant(null);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const merchantColumns: ColumnsType<MallMerchant> = [
    { title: t("mall.merchantName"), dataIndex: "name" },
    {
      title: t("mall.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    {
      title: t("mall.commissionBps"),
      dataIndex: "commission_bps",
      render: (value: number) => `${value} bps`,
    },
    { title: t("mall.currency"), dataIndex: "currency" },
    { title: t("mall.contact"), dataIndex: "contact_name", render: (v) => v || "-" },
    { title: t("mall.phone"), dataIndex: "contact_phone", render: (v) => v || "-" },
    {
      title: t("mall.tenant"),
      dataIndex: "tenant_id",
      render: (value: string | null | undefined) => value ?? "-",
    },
    {
      title: t("mall.actions"),
      key: "actions",
      render: (_, row) => (
        <Space size={0} wrap>
          <Button type="link" onClick={() => setBalanceId(row.id)}>
            {t("mall.balance")}
          </Button>
          {canSettle ? (
            <Button
              type="link"
              onClick={() => {
                setSettleMerchant(row);
                settleForm.setFieldsValue({
                  period_start: "",
                  period_end: "",
                });
              }}
            >
              {t("mall.settle")}
            </Button>
          ) : null}
          {canWrite ? (
            <Button
              type="link"
              onClick={() => {
                merchantForm.resetFields();
                merchantForm.setFieldsValue({
                  id: row.id,
                  name: row.name,
                  status: row.status,
                  contact_name: row.contact_name ?? "",
                  contact_phone: row.contact_phone ?? "",
                  commission_bps: row.commission_bps,
                  currency: row.currency,
                });
                setMerchantOpen(true);
              }}
            >
              {t("mall.edit")}
            </Button>
          ) : null}
        </Space>
      ),
    },
  ];

  const settlementColumns: ColumnsType<MallSettlement> = [
    { title: t("mall.merchant"), dataIndex: "merchant_id" },
    { title: t("mall.periodStart"), dataIndex: "period_start" },
    { title: t("mall.periodEnd"), dataIndex: "period_end" },
    {
      title: t("mall.gross"),
      dataIndex: "gross_cents",
      render: (value: number, row) => money(value, merchantCurrencies.get(row.merchant_id)),
    },
    {
      title: t("mall.commission"),
      dataIndex: "commission_cents",
      render: (value: number, row) =>
        money(value, merchantCurrencies.get(row.merchant_id)),
    },
    {
      title: t("mall.refunded"),
      dataIndex: "refund_cents",
      render: (value: number, row) =>
        money(value, merchantCurrencies.get(row.merchant_id)),
    },
    {
      title: t("mall.net"),
      dataIndex: "net_cents",
      render: (value: number, row) =>
        money(value, merchantCurrencies.get(row.merchant_id)),
    },
    {
      title: t("mall.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    {
      title: t("mall.createdAt"),
      dataIndex: "created_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
  ];

  const ledgerColumns: ColumnsType<MallLedgerEntry> = [
    { title: t("mall.kind"), dataIndex: "kind" },
    {
      title: t("mall.amount"),
      dataIndex: "amount_cents",
      render: (value: number) => money(value, balanceCurrency),
    },
    { title: t("mall.orderId"), dataIndex: "order_id", render: (v) => v || "-" },
    {
      title: t("mall.settled"),
      dataIndex: "settled",
      render: (value: boolean) => (value ? t("common.yes") : t("common.no")),
    },
    {
      title: t("mall.createdAt"),
      dataIndex: "created_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
  ];

  return (
    <Space orientation="vertical" size="large" style={{ width: "100%" }}>
      <Card className="fa-card"
        title={singleMode ? t("mall.defaultMerchant") : t("mall.merchants")}
        extra={
          canWrite && !singleMode ? (
            <Button
              type="primary"
              onClick={() => {
                merchantForm.resetFields();
                merchantForm.setFieldsValue({
                  status: "active",
                  commission_bps: 0,
                  currency: "CNY",
                });
                setMerchantOpen(true);
              }}
            >
              {t("mall.newMerchant")}
            </Button>
          ) : null
        }
      >
        {merchantsQuery.isError ? (
          <Alert
            type="error"
            showIcon
            title={String(merchantsQuery.error)}
            style={{ marginBottom: 16 }}
          />
        ) : null}
        <Table<MallMerchant>
          rowKey="id"
          loading={merchantsQuery.isLoading}
          dataSource={merchants}
          columns={merchantColumns}
          pagination={false}
        />
      </Card>

      <Card className="fa-card" title={t("mall.settlements")}>
        <Table<MallSettlement>
          rowKey="id"
          loading={settlementsQuery.isLoading}
          dataSource={settlements}
          columns={settlementColumns}
          pagination={{ pageSize: 20, showSizeChanger: false }}
        />
      </Card>

      <Modal
        open={merchantOpen}
        title={merchantForm.getFieldValue("id") ? t("mall.editMerchant") : t("mall.newMerchant")}
        confirmLoading={saveMerchant.isPending}
        onCancel={() => {
          merchantForm.resetFields();
          setMerchantOpen(false);
        }}
        onOk={() =>
          void merchantForm.validateFields().then((values) => {
            saveMerchant.mutate({
              ...values,
              contact_name: values.contact_name || null,
              contact_phone: values.contact_phone || null,
            });
          })
        }
        forceRender
      >
        <Form<MallMerchantInput> form={merchantForm} layout="vertical">
          <Form.Item name="id" hidden>
            <Input />
          </Form.Item>
          <Form.Item name="name" label={t("mall.merchantName")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="status" label={t("mall.status")}>
            <Select
              options={mallStatusOptions(t, ["active", "suspended", "closed"])}
            />
          </Form.Item>
          <Form.Item name="commission_bps" label={t("mall.commissionBps")}>
            <InputNumber min={0} max={10000} style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item name="currency" label={t("mall.currency")}>
            <Select
              options={["CNY", "USD", "EUR", "GBP", "JPY"].map((value) => ({
                value,
                label: value,
              }))}
            />
          </Form.Item>
          <Form.Item name="contact_name" label={t("mall.contact")}>
            <Input />
          </Form.Item>
          <Form.Item name="contact_phone" label={t("mall.phone")}>
            <Input />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        open={settleMerchant != null}
        title={`${t("mall.settle")} · ${settleMerchant?.name ?? ""}`}
        confirmLoading={settle.isPending}
        onCancel={() => setSettleMerchant(null)}
        onOk={() =>
          void settleForm.validateFields().then((values) =>
            settle.mutate({
              merchant_id: settleMerchant?.id ?? "",
              period_start: values.period_start,
              period_end: values.period_end,
            }),
          )
        }
        forceRender
      >
        <Form form={settleForm} layout="vertical">
          <Form.Item
            name="period_start"
            label={t("mall.periodStart")}
            rules={[{ required: true }]}
          >
            <Input placeholder="2026-12-01" />
          </Form.Item>
          <Form.Item
            name="period_end"
            label={t("mall.periodEnd")}
            rules={[{ required: true }]}
          >
            <Input placeholder="2026-12-31" />
          </Form.Item>
        </Form>
      </Modal>

      <Drawer
        open={balanceId != null}
        size={DIALOG_WIDTHS.tableDrawer}
        title={t("mall.balance")}
        onClose={() => setBalanceId(null)}
      >
        <Descriptions size="small" column={1} style={{ marginBottom: 16 }}>
          <Descriptions.Item label={t("mall.balance")}>
            {money(balanceQuery.data?.balance_cents, balanceCurrency)}
          </Descriptions.Item>
        </Descriptions>
        <Table<MallLedgerEntry>
          rowKey="id"
          size="small"
          loading={balanceQuery.isLoading}
          dataSource={balanceQuery.data?.ledger ?? []}
          columns={ledgerColumns}
          pagination={{ pageSize: 20, showSizeChanger: false }}
        />
      </Drawer>
    </Space>
  );
}
