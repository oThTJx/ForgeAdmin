import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Alert,
  App,
  Button,
  Card,
  DatePicker,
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
import dayjs from "dayjs";
import type { Dayjs } from "dayjs";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/core/auth/identity";
import { formatDateTime } from "@/core/platform/format";
import { adminQueryKeys } from "@/core/query/keys";
import { mallApi } from "@/runtime/forge-client";
import type {
  MallCoupon,
  MallCouponInput,
  MallFullReduction,
  MallFullReductionInput,
} from "@/core/http/mall-api";
import { FlashSalesCard } from "./FlashSalesCard";
import { MarketingActivitiesCard } from "./MarketingActivitiesCard";
import { can, centsToYuan, money, statusColor, yuanToCents, mallStatusLabel, mallStatusOptions } from "./shared";

type FullFormValue = {
  id?: string;
  name: string;
  threshold_yuan: number;
  discount_yuan: number;
  currency: string;
  window: [Dayjs, Dayjs];
  status: string;
};

type CouponFormValue = {
  id?: string;
  code: string;
  name: string;
  kind: "fixed" | "percent";
  value: number;
  min_spend_yuan: number;
  max_discount_yuan?: number | null;
  window: [Dayjs, Dayjs];
  total_quota: number;
  per_member_limit: number;
  status: string;
  currency: string;
};

export function PromotionsTab() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canWrite = can(permissions, "mall.promotion.manage");

  const [open, setOpen] = useState(false);
  const [form] = Form.useForm<CouponFormValue>();
  const kind = Form.useWatch("kind", form) ?? "fixed";
  const [fullOpen, setFullOpen] = useState(false);
  const [fullForm] = Form.useForm<FullFormValue>();

  const couponsQuery = useQuery({
    queryKey: adminQueryKeys.mall.coupons(),
    queryFn: mallApi.coupons,
  });
  const fullQuery = useQuery({
    queryKey: adminQueryKeys.mall.fullReductions(),
    queryFn: mallApi.fullReductions,
  });
  const coupons = couponsQuery.data?.data ?? [];
  const fullReductions = fullQuery.data?.data ?? [];

  const save = useMutation({
    mutationFn: (body: MallCouponInput) => mallApi.saveCoupon(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() });
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const saveFull = useMutation({
    mutationFn: (body: MallFullReductionInput) => mallApi.saveFullReduction(body),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setFullOpen(false);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() });
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const fullColumns: ColumnsType<MallFullReduction> = [
    { title: t("mall.promotionName"), dataIndex: "name" },
    {
      title: t("mall.threshold"),
      dataIndex: "threshold_cents",
      render: (value: number, row) => money(value, row.currency),
    },
    {
      title: t("mall.discount"),
      dataIndex: "discount_cents",
      render: (value: number, row) => money(value, row.currency),
    },
    { title: t("mall.currency"), dataIndex: "currency" },
    {
      title: t("mall.couponWindow"),
      key: "window",
      render: (_, row) =>
        row.starts_at_unix_ms === 0 && row.ends_at_unix_ms === 0
          ? t("cms.always")
          : `${formatDateTime(row.starts_at_unix_ms)} → ${formatDateTime(row.ends_at_unix_ms)}`,
    },
    {
      title: t("mall.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    {
      title: t("mall.actions"),
      key: "actions",
      render: (_, row) =>
        canWrite ? (
          <Button
            type="link"
            onClick={() => {
              fullForm.setFieldsValue({
                id: row.id,
                name: row.name,
                threshold_yuan: row.threshold_cents / 100,
                discount_yuan: row.discount_cents / 100,
                currency: row.currency,
                window:
                  row.starts_at_unix_ms || row.ends_at_unix_ms
                    ? [dayjs(row.starts_at_unix_ms), dayjs(row.ends_at_unix_ms)]
                    : [dayjs(), dayjs().add(30, "day")],
                status: row.status,
              });
              setFullOpen(true);
            }}
          >
            {t("mall.edit")}
          </Button>
        ) : null,
    },
  ];

  const openCreate = () => {
    form.resetFields();
    form.setFieldsValue({
      code: "",
      name: "",
      kind: "fixed",
      value: 0,
      min_spend_yuan: 0,
      total_quota: 0,
      per_member_limit: 1,
      status: "active",
      currency: "CNY",
      window: [dayjs().startOf("day"), dayjs().add(30, "day").endOf("day")],
    });
    setOpen(true);
  };

  const submit = async () => {
    const values = await form.validateFields();
    save.mutate({
      id: values.id,
      code: values.code,
      name: values.name,
      kind: values.kind,
      value:
        values.kind === "fixed" ? yuanToCents(values.value) : Math.round(values.value * 100),
      min_spend_cents: yuanToCents(values.min_spend_yuan),
      max_discount_cents:
        values.max_discount_yuan == null ? null : yuanToCents(values.max_discount_yuan),
      starts_at_unix_ms: values.window[0].valueOf(),
      ends_at_unix_ms: values.window[1].valueOf(),
      total_quota: values.total_quota,
      per_member_limit: values.per_member_limit,
      status: values.status,
      currency: values.currency,
    });
  };

  const columns: ColumnsType<MallCoupon> = [
    { title: t("mall.couponCode"), dataIndex: "code" },
    { title: t("mall.couponName"), dataIndex: "name" },
    {
      title: t("mall.couponValue"),
      key: "value",
      render: (_, row) =>
        row.kind === "percent"
          ? `${row.value / 100}%`
          : money(row.value, row.currency),
    },
    {
      title: t("mall.minSpend"),
      dataIndex: "min_spend_cents",
      render: (value: number, row) => money(value, row.currency),
    },
    {
      title: t("mall.couponWindow"),
      key: "window",
      render: (_, row) =>
        `${formatDateTime(row.starts_at_unix_ms)} → ${formatDateTime(row.ends_at_unix_ms)}`,
    },
    {
      title: t("mall.couponQuota"),
      key: "quota",
      render: (_, row) =>
        `${row.used_count}/${row.total_quota === 0 ? "∞" : row.total_quota} · ${t(
          "mall.perMember",
          { count: row.per_member_limit },
        )}`,
    },
    {
      title: t("mall.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    {
      title: t("mall.actions"),
      key: "actions",
      render: (_, row) =>
        canWrite ? (
          <Button
            type="link"
            onClick={() => {
              form.setFieldsValue({
                id: row.id,
                code: row.code,
                name: row.name,
                kind: row.kind,
                value:
                  row.kind === "fixed" ? centsToYuan(row.value) : row.value / 100,
                min_spend_yuan: centsToYuan(row.min_spend_cents),
                max_discount_yuan:
                  row.max_discount_cents == null
                    ? null
                    : centsToYuan(row.max_discount_cents),
                window: [dayjs(row.starts_at_unix_ms), dayjs(row.ends_at_unix_ms)],
                total_quota: row.total_quota,
                per_member_limit: row.per_member_limit,
                status: row.status,
                currency: row.currency,
              });
              setOpen(true);
            }}
          >
            {t("mall.edit")}
          </Button>
        ) : null,
    },
  ];

  return (
    <Card className="fa-card"
      title={t("mall.promotions")}
      extra={
        canWrite ? (
          <Button type="primary" onClick={openCreate}>
            {t("mall.newCoupon")}
          </Button>
        ) : null
      }
    >
      {couponsQuery.isError ? (
        <Alert
          type="error"
          showIcon
          title={String(couponsQuery.error)}
          style={{ marginBottom: 16 }}
        />
      ) : null}
      <Table<MallCoupon>
        rowKey="id"
        loading={couponsQuery.isLoading}
        dataSource={coupons}
        columns={columns}
        pagination={{ pageSize: 20, showSizeChanger: false }}
      />

      <FlashSalesCard />

      <MarketingActivitiesCard />

      <Card className="fa-card"
        title={t("mall.fullReductions")}
        style={{ marginTop: 24 }}
        extra={
          canWrite ? (
            <Button
              type="primary"
              onClick={() => {
                fullForm.resetFields();
                fullForm.setFieldsValue({
                  threshold_yuan: 0,
                  discount_yuan: 0,
                  currency: "CNY",
                  status: "active",
                  window: [dayjs(), dayjs().add(30, "day")],
                });
                setFullOpen(true);
              }}
            >
              {t("mall.newFullReduction")}
            </Button>
          ) : null
        }
      >
        <Table<MallFullReduction>
          rowKey="id"
          loading={fullQuery.isLoading}
          dataSource={fullReductions}
          columns={fullColumns}
          pagination={{ pageSize: 20, showSizeChanger: false }}
        />
      </Card>

      <Modal
        open={fullOpen}
        title={
          fullForm.getFieldValue("id")
            ? t("mall.editFullReduction")
            : t("mall.newFullReduction")
        }
        confirmLoading={saveFull.isPending}
        onCancel={() => setFullOpen(false)}
        onOk={() =>
          void fullForm.validateFields().then((values) =>
            saveFull.mutate({
              id: values.id,
              name: values.name,
              threshold_cents: yuanToCents(values.threshold_yuan),
              discount_cents: yuanToCents(values.discount_yuan),
              currency: values.currency,
              starts_at_unix_ms: values.window[0].valueOf(),
              ends_at_unix_ms: values.window[1].valueOf(),
              status: values.status,
            }),
          )
        }
        forceRender
      >
        <Form form={fullForm} layout="vertical">
          <Form.Item name="id" hidden>
            <Input />
          </Form.Item>
          <Form.Item
            name="name"
            label={t("mall.promotionName")}
            rules={[{ required: true }]}
          >
            <Input />
          </Form.Item>
          <Space size="middle" wrap>
            <Form.Item name="threshold_yuan" label={t("mall.threshold")}>
              <InputNumber min={0} precision={2} style={{ width: 150 }} />
            </Form.Item>
            <Form.Item name="discount_yuan" label={t("mall.discount")}>
              <InputNumber min={0} precision={2} style={{ width: 150 }} />
            </Form.Item>
            <Form.Item name="currency" label={t("mall.currency")}>
              <Select
                style={{ width: 110 }}
                options={["CNY", "USD", "EUR", "GBP", "JPY"].map((value) => ({
                  value,
                  label: value,
                }))}
              />
            </Form.Item>
            <Form.Item name="status" label={t("mall.status")}>
              <Select
                style={{ width: 130 }}
                options={mallStatusOptions(t, ["active", "disabled"])}
              />
            </Form.Item>
          </Space>
          <Form.Item name="window" label={t("mall.couponWindow")} rules={[{ required: true }]}>
            <DatePicker.RangePicker showTime style={{ width: "100%" }} />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        open={open}
        title={form.getFieldValue("id") ? t("mall.editCoupon") : t("mall.newCoupon")}
        confirmLoading={save.isPending}
        onCancel={() => setOpen(false)}
        onOk={() => void submit()}
        forceRender
      >
        <Form<CouponFormValue> form={form} layout="vertical">
          <Form.Item name="id" hidden>
            <Input />
          </Form.Item>
          <Space size="middle" wrap>
            <Form.Item name="code" label={t("mall.couponCode")} rules={[{ required: true }]}>
              <Input style={{ width: 180 }} />
            </Form.Item>
            <Form.Item name="kind" label={t("mall.couponKind")}>
              <Select
                style={{ width: 140 }}
                options={[
                  { value: "fixed", label: t("mall.fixedAmount") },
                  { value: "percent", label: t("mall.percentOff") },
                ]}
              />
            </Form.Item>
            <Form.Item name="value" label={kind === "fixed" ? t("mall.amountYuan") : "%"} rules={[{ required: true }]}>
              <InputNumber min={0} precision={kind === "fixed" ? 2 : 1} style={{ width: 130 }} />
            </Form.Item>
            <Form.Item name="currency" label={t("mall.currency")}>
              <Select
                style={{ width: 110 }}
                options={["CNY", "USD", "EUR", "GBP", "JPY"].map((value) => ({
                  value,
                  label: value,
                }))}
              />
            </Form.Item>
            <Form.Item name="status" label={t("mall.status")}>
              <Select
                style={{ width: 130 }}
                options={mallStatusOptions(t, ["active", "disabled"])}
              />
            </Form.Item>
          </Space>
          <Form.Item name="name" label={t("mall.couponName")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Space size="middle" wrap>
            <Form.Item name="min_spend_yuan" label={t("mall.minSpend")}>
              <InputNumber min={0} precision={2} style={{ width: 150 }} />
            </Form.Item>
            <Form.Item name="max_discount_yuan" label={t("mall.maxDiscount")}>
              <InputNumber min={0} precision={2} style={{ width: 150 }} />
            </Form.Item>
          </Space>
          <Form.Item name="window" label={t("mall.couponWindow")} rules={[{ required: true }]}>
            <DatePicker.RangePicker showTime style={{ width: "100%" }} />
          </Form.Item>
          <Space size="middle" wrap>
            <Form.Item name="total_quota" label={t("mall.totalQuota")} extra={t("mall.zeroUnlimited")}>
              <InputNumber min={0} precision={0} style={{ width: 150 }} />
            </Form.Item>
            <Form.Item name="per_member_limit" label={t("mall.perMemberLimit")}>
              <InputNumber min={1} precision={0} style={{ width: 150 }} />
            </Form.Item>
          </Space>
        </Form>
      </Modal>
    </Card>
  );
}
