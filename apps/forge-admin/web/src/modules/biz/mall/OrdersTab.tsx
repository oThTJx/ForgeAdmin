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
  Popconfirm,
  Select,
  Space,
  Table,
  Tag,
  Timeline,
  Typography,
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
  MallOrderItem,
  MallOrderView,
  MallPayment,
  MallRefund,
  MallShipment,
} from "@/core/http/mall-api";
import { can, centsToYuan, money, statusColor, yuanToCents, mallStatusLabel, mallStatusOptions } from "./shared";

export function OrdersTab() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canManage = can(permissions, "mall.order.manage");
  const canRefund = can(permissions, "mall.refund.manage");

  const [page, setPage] = useState(1);
  const [filters, setFilters] = useState({
    status: "",
    merchant_id: "",
    buyer_id: "",
    checkout_no: "",
  });
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [payOpen, setPayOpen] = useState(false);
  const [payForm] = Form.useForm<{
    provider: string;
    channel?: string;
    external_no?: string;
    amount_yuan: number;
  }>();
  const [shipOpen, setShipOpen] = useState(false);
  const [shipForm] = Form.useForm<{ carrier: string; tracking_no: string }>();
  const [refundOpen, setRefundOpen] = useState(false);
  const [refundForm] = Form.useForm<{
    order_item_id?: string;
    amount_yuan: number;
    quantity?: number;
    reason: string;
  }>();

  const merchantsQuery = useQuery({
    queryKey: adminQueryKeys.mall.merchants(),
    queryFn: mallApi.merchants,
  });
  const orderQuery = { ...filters, page, pageSize: 20 };
  const ordersQuery = useQuery({
    queryKey: adminQueryKeys.mall.orders(orderQuery),
    queryFn: () => mallApi.orders(orderQuery),
  });
  const detailQuery = useQuery({
    queryKey: adminQueryKeys.mall.order(selectedId ?? ""),
    queryFn: () => mallApi.order(selectedId ?? ""),
    enabled: selectedId != null,
  });

  const merchants = merchantsQuery.data?.data ?? [];
  const orders = ordersQuery.data?.data ?? [];
  const detail = detailQuery.data?.data;

  const invalidate = async () => {
    await queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.orders() });
    if (selectedId) {
      await queryClient.invalidateQueries({
        queryKey: adminQueryKeys.mall.order(selectedId),
      });
    }
  };

  const pay = useMutation({
    mutationFn: (body: {
      provider: string;
      channel?: string | null;
      external_no?: string | null;
      amount_cents: number;
    }) => mallApi.payOrder(selectedId ?? "", body),
    onSuccess: async () => {
      message.success(t("mall.orderPaid"));
      setPayOpen(false);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const ship = useMutation({
    mutationFn: (body: { carrier: string; tracking_no: string }) =>
      mallApi.shipOrder(selectedId ?? "", body),
    onSuccess: async () => {
      message.success(t("mall.orderShipped"));
      setShipOpen(false);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const deliver = useMutation({
    mutationFn: () => mallApi.deliverOrder(selectedId ?? ""),
    onSuccess: async () => {
      message.success(t("mall.orderDelivered"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const cancel = useMutation({
    mutationFn: () => mallApi.cancelOrder(selectedId ?? ""),
    onSuccess: async () => {
      message.success(t("mall.orderCancelled"));
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const refund = useMutation({
    mutationFn: (body: {
      order_item_id?: string | null;
      amount_cents: number;
      quantity?: number | null;
      reason: string;
    }) => mallApi.createRefund({ order_id: selectedId ?? "", ...body }),
    onSuccess: async () => {
      message.success(t("mall.refundCreated"));
      setRefundOpen(false);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const merchantNames = new Map(merchants.map((row) => [row.id, row.name]));

  const columns: ColumnsType<MallOrderView> = [
    { title: t("mall.orderNo"), dataIndex: "order_no" },
    { title: t("mall.buyer"), dataIndex: "buyer_id" },
    {
      title: t("mall.merchant"),
      dataIndex: "merchant_id",
      render: (value: string) => merchantNames.get(value) ?? value,
    },
    {
      title: t("mall.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    {
      title: t("mall.paymentStatus"),
      dataIndex: "payment_status",
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    {
      title: t("mall.fulfillmentStatus"),
      dataIndex: "fulfillment_status",
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    {
      title: t("mall.payable"),
      dataIndex: "payable_cents",
      render: (value: number, row) => money(value, row.currency),
    },
    {
      title: t("mall.paid"),
      dataIndex: "paid_cents",
      render: (value: number, row) => money(value, row.currency),
    },
    {
      title: t("mall.refunded"),
      dataIndex: "refunded_cents",
      render: (value: number, row) => money(value, row.currency),
    },
    {
      title: t("mall.createdAt"),
      dataIndex: "created_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
    {
      title: t("mall.actions"),
      key: "actions",
      render: (_, row) => (
        <Button type="link" onClick={() => setSelectedId(row.id)}>
          {t("mall.detail")}
        </Button>
      ),
    },
  ];

  const itemColumns: ColumnsType<MallOrderItem> = [
    { title: t("mall.productTitle"), dataIndex: "product_title" },
    { title: t("mall.skuCode"), dataIndex: "sku_code" },
    {
      title: t("mall.price"),
      dataIndex: "unit_price_cents",
      render: (value: number) => money(value, detail?.currency),
    },
    { title: t("mall.quantity"), dataIndex: "quantity" },
    {
      title: t("mall.total"),
      dataIndex: "total_cents",
      render: (value: number) => money(value, detail?.currency),
    },
    { title: t("mall.refundedQuantity"), dataIndex: "refunded_quantity" },
  ];

  const paymentColumns: ColumnsType<MallPayment> = [
    { title: t("mall.provider"), dataIndex: "provider" },
    { title: t("mall.channel"), dataIndex: "channel", render: (v) => v || "-" },
    {
      title: t("mall.amount"),
      dataIndex: "amount_cents",
      render: (value: number, row) => money(value, "currency" in row ? (row as { currency?: string }).currency : detail?.currency),
    },
    { title: t("mall.externalNo"), dataIndex: "external_no", render: (v) => v || "-" },
    {
      title: t("mall.createdAt"),
      dataIndex: "created_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
  ];

  const shipmentColumns: ColumnsType<MallShipment> = [
    { title: t("mall.carrier"), dataIndex: "carrier" },
    { title: t("mall.trackingNo"), dataIndex: "tracking_no" },
    {
      title: t("mall.shippedAt"),
      dataIndex: "shipped_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
  ];

  const refundColumns: ColumnsType<MallRefund> = [
    {
      title: t("mall.amount"),
      dataIndex: "amount_cents",
      render: (value: number, row) => money(value, row.currency),
    },
    { title: t("mall.reason"), dataIndex: "reason" },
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

  const canPay = detail?.payment_status === "unpaid" && detail?.status === "pending_payment";
  const canShip = detail?.status === "paid";
  const canDeliver = detail?.status === "shipped";
  const canCancel = detail?.status === "pending_payment";
  const canRefundNow =
    (detail?.paid_cents ?? 0) > (detail?.refunded_cents ?? 0) &&
    ["paid", "shipped", "completed"].includes(detail?.status ?? "");

  return (
    <Card className="fa-card" title={t("mall.orders")}>
      <Space wrap style={{ marginBottom: 16 }}>
        <Select
          allowClear
          placeholder={t("mall.status")}
          style={{ width: 170 }}
          options={mallStatusOptions(t, [
            "pending_payment",
            "paid",
            "shipped",
            "completed",
            "cancelled",
          ])}
          onChange={(status) => {
            setPage(1);
            setFilters((prev) => ({ ...prev, status: status ?? "" }));
          }}
        />
        <Select
          allowClear
          placeholder={t("mall.merchant")}
          style={{ width: 180 }}
          options={merchants.map((row) => ({ value: row.id, label: row.name }))}
          onChange={(merchant_id) => {
            setPage(1);
            setFilters((prev) => ({ ...prev, merchant_id: merchant_id ?? "" }));
          }}
        />
        <Input.Search
          allowClear
          placeholder={t("mall.buyer")}
          style={{ width: 180 }}
          onSearch={(buyer_id) => {
            setPage(1);
            setFilters((prev) => ({ ...prev, buyer_id }));
          }}
        />
        <Input.Search
          allowClear
          placeholder={t("mall.checkoutNo")}
          style={{ width: 200 }}
          onSearch={(checkout_no) => {
            setPage(1);
            setFilters((prev) => ({ ...prev, checkout_no }));
          }}
        />
      </Space>
      {ordersQuery.isError ? (
        <Alert
          type="error"
          showIcon
          title={String(ordersQuery.error)}
          style={{ marginBottom: 16 }}
        />
      ) : null}
      <Table<MallOrderView>
        rowKey="id"
        loading={ordersQuery.isLoading}
        dataSource={orders}
        columns={columns}
        pagination={{
          current: page,
          pageSize: 20,
          total: ordersQuery.data?.total ?? 0,
          showSizeChanger: false,
          onChange: setPage,
        }}
      />

      <Drawer
        open={selectedId != null}
        size={DIALOG_WIDTHS.detailDrawer}
        title={detail?.order_no ?? t("mall.orderDetail")}
        onClose={() => setSelectedId(null)}
        extra={
          <Space wrap>
            {canManage && canPay ? (
              <Button
                type="primary"
                onClick={() => {
                  payForm.setFieldsValue({
                    provider: "manual",
                    channel: "",
                    external_no: "",
                    amount_yuan: centsToYuan(detail?.payable_cents),
                  });
                  setPayOpen(true);
                }}
              >
                {t("mall.markPaid")}
              </Button>
            ) : null}
            {canManage && canShip ? (
              <Button
                onClick={() => {
                  shipForm.setFieldsValue({ carrier: "", tracking_no: "" });
                  setShipOpen(true);
                }}
              >
                {t("mall.ship")}
              </Button>
            ) : null}
            {canManage && canDeliver ? (
              <Button onClick={() => deliver.mutate()}>{t("mall.deliver")}</Button>
            ) : null}
            {canManage && canCancel ? (
              <Popconfirm
                title={t("mall.confirmCancel")}
                okButtonProps={{ danger: true }}
                onConfirm={() => cancel.mutate()}
              >
                <Button danger>{t("mall.cancelOrder")}</Button>
              </Popconfirm>
            ) : null}
            {canRefund && canRefundNow ? (
              <Button
                onClick={() => {
                  refundForm.setFieldsValue({
                    amount_yuan: centsToYuan(
                      (detail?.paid_cents ?? 0) - (detail?.refunded_cents ?? 0),
                    ),
                    reason: "",
                    quantity: undefined,
                    order_item_id: undefined,
                  });
                  setRefundOpen(true);
                }}
              >
                {t("mall.requestRefund")}
              </Button>
            ) : null}
          </Space>
        }
      >
        {detail ? (
          <Space orientation="vertical" size="large" style={{ width: "100%" }}>
            <Descriptions size="small" column={2} bordered>
              <Descriptions.Item label={t("mall.status")}>
                <Tag color={statusColor(detail.status)}>{detail.status}</Tag>
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.paymentStatus")}>
                <Tag color={statusColor(detail.payment_status)}>
                  {detail.payment_status}
                </Tag>
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.fulfillmentStatus")}>
                <Tag color={statusColor(detail.fulfillment_status)}>
                  {detail.fulfillment_status}
                </Tag>
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.merchant")}>
                {merchantNames.get(detail.merchant_id) ?? detail.merchant_id}
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.buyer")}>{detail.buyer_id}</Descriptions.Item>
              <Descriptions.Item label={t("mall.checkoutNo")}>
                {detail.checkout_no}
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.currency")}>
                {detail.currency}
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.payable")}>
                {money(detail.payable_cents, detail.currency)}
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.paid")}>
                {money(detail.paid_cents, detail.currency)}
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.refunded")}>
                {money(detail.refunded_cents, detail.currency)}
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.tax")}>
                {money(detail.tax_cents, detail.currency)}
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.shipping")}>
                {money(detail.shipping_cents, detail.currency)}
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.memberDiscount")}>
                {money(detail.member_discount_cents, detail.currency)}
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.pointsDiscount")}>
                {money(detail.points_discount_cents, detail.currency)}
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.tenant")}>
                {detail.tenant_id ?? "-"}
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.address")} span={2}>
                <Typography.Text code>
                  {JSON.stringify(detail.address ?? {})}
                </Typography.Text>
              </Descriptions.Item>
              <Descriptions.Item label={t("mall.remark")} span={2}>
                {detail.remark ?? "-"}
              </Descriptions.Item>
            </Descriptions>

            <Table<MallOrderItem>
              size="small"
              rowKey="id"
              dataSource={detail.items}
              columns={itemColumns}
              pagination={false}
              title={() => t("mall.items")}
            />
            <Table<MallPayment>
              size="small"
              rowKey="id"
              dataSource={detail.payments}
              columns={paymentColumns}
              pagination={false}
              title={() => t("mall.payments")}
            />
            <Table<MallShipment>
              size="small"
              rowKey="id"
              dataSource={detail.shipments}
              columns={shipmentColumns}
              pagination={false}
              title={() => t("mall.shipments")}
            />
            <Table<MallRefund>
              size="small"
              rowKey="id"
              dataSource={detail.refunds}
              columns={refundColumns}
              pagination={false}
              title={() => t("mall.refunds")}
            />
            <Card size="small" title={t("mall.events")}>
              <Timeline
                items={detail.events.map((event) => ({
                  children: (
                    <Space orientation="vertical" size={0}>
                      <strong>{event.event}</strong>
                      <span>
                        {formatDateTime(event.created_at_unix_ms)}
                        {event.actor ? ` · ${event.actor}` : ""}
                      </span>
                      {event.to_status ? <Tag>{event.to_status}</Tag> : null}
                      {event.note ? <span>{event.note}</span> : null}
                    </Space>
                  ),
                }))}
              />
            </Card>
          </Space>
        ) : null}
      </Drawer>

      <Modal
        open={payOpen}
        title={t("mall.markPaid")}
        confirmLoading={pay.isPending}
        onCancel={() => setPayOpen(false)}
        onOk={() =>
          void payForm.validateFields().then((values) =>
            pay.mutate({
              provider: values.provider,
              channel: values.channel || null,
              external_no: values.external_no || null,
              amount_cents: yuanToCents(values.amount_yuan),
            }),
          )
        }
        forceRender
      >
        <Form form={payForm} layout="vertical">
          <Form.Item name="provider" label={t("mall.provider")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="channel" label={t("mall.channel")}>
            <Input />
          </Form.Item>
          <Form.Item name="external_no" label={t("mall.externalNo")}>
            <Input />
          </Form.Item>
          <Form.Item name="amount_yuan" label={t("mall.amountYuan")} rules={[{ required: true }]}>
            <InputNumber min={0} precision={2} style={{ width: "100%" }} />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        open={shipOpen}
        title={t("mall.ship")}
        confirmLoading={ship.isPending}
        onCancel={() => setShipOpen(false)}
        onOk={() => void shipForm.validateFields().then((values) => ship.mutate(values))}
        forceRender
      >
        <Form form={shipForm} layout="vertical">
          <Form.Item name="carrier" label={t("mall.carrier")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item
            name="tracking_no"
            label={t("mall.trackingNo")}
            rules={[{ required: true }]}
          >
            <Input />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        open={refundOpen}
        title={t("mall.requestRefund")}
        confirmLoading={refund.isPending}
        onCancel={() => setRefundOpen(false)}
        onOk={() =>
          void refundForm.validateFields().then((values) =>
            refund.mutate({
              order_item_id: values.order_item_id || null,
              quantity: values.quantity ?? null,
              amount_cents: yuanToCents(values.amount_yuan),
              reason: values.reason,
            }),
          )
        }
        forceRender
      >
        <Form form={refundForm} layout="vertical">
          <Form.Item name="order_item_id" label={t("mall.item")}>
            <Select
              allowClear
              options={(detail?.items ?? []).map((item) => ({
                value: item.id,
                label: `${item.product_title} · ${item.sku_code}`,
              }))}
            />
          </Form.Item>
          <Form.Item name="amount_yuan" label={t("mall.amountYuan")} rules={[{ required: true }]}>
            <InputNumber min={0} precision={2} style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item
            name="quantity"
            label={t("mall.quantity")}
            dependencies={["order_item_id"]}
            rules={[
              ({ getFieldValue }) => ({
                validator: async (_, value) => {
                  if (getFieldValue("order_item_id") && (!value || value < 1)) {
                    throw new Error(t("mall.quantityRequired"));
                  }
                },
              }),
            ]}
          >
            <InputNumber min={1} precision={0} style={{ width: "100%" }} />
          </Form.Item>
          <Form.Item name="reason" label={t("mall.reason")} rules={[{ required: true }]}>
            <Input.TextArea rows={3} />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}
