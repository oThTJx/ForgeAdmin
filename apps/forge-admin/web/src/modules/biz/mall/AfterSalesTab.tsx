import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  App,
  Button,
  Card,
  Checkbox,
  Form,
  Input,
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
import { adminQueryKeys } from "@/core/query/keys";
import { mallApi } from "@/runtime/forge-client";
import type {
  MallInvoiceRequest,
  MallReturnRequest,
  MallReview,
} from "@/core/http/mall-api";
import { can, statusColor } from "./shared";

type ReviewAction = {
  review: MallReview;
  status: "approved" | "rejected";
};

type InvoiceAction = {
  invoice: MallInvoiceRequest;
  status: "issued" | "rejected";
};

type ReturnAction = {
  ret: MallReturnRequest;
  status: string;
  createRefund: boolean;
};

export function AfterSalesTab() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canReview = can(permissions, "mall.review.manage");
  const canInvoice = can(permissions, "mall.invoice.manage");

  const [reviewStatus, setReviewStatus] = useState("");
  const [reviewAction, setReviewAction] = useState<ReviewAction | null>(null);
  const [reviewForm] = Form.useForm<{ reply?: string }>();
  const [invoiceStatus, setInvoiceStatus] = useState("");
  const [invoiceAction, setInvoiceAction] = useState<InvoiceAction | null>(null);
  const [invoiceForm] = Form.useForm<{ invoice_url?: string; note?: string }>();
  const [returnStatus, setReturnStatus] = useState("");
  const [returnAction, setReturnAction] = useState<ReturnAction | null>(null);
  const [returnForm] = Form.useForm<{ note?: string; create_refund?: boolean }>();

  const reviewsQuery = useQuery({
    queryKey: adminQueryKeys.mall.reviews({ status: reviewStatus }),
    queryFn: () => mallApi.reviews({ status: reviewStatus || undefined, pageSize: 100 }),
  });
  const invoicesQuery = useQuery({
    queryKey: adminQueryKeys.mall.invoices(invoiceStatus),
    queryFn: () => mallApi.invoices(invoiceStatus || undefined),
  });
  const returnsQuery = useQuery({
    queryKey: adminQueryKeys.mall.returns(returnStatus),
    queryFn: () => mallApi.returns(returnStatus || undefined),
  });
  const reviews = reviewsQuery.data?.data ?? [];
  const invoices = invoicesQuery.data?.data ?? [];
  const returns = returnsQuery.data?.data ?? [];

  const invalidate = () =>
    queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() });

  const moderate = useMutation({
    mutationFn: ({
      id,
      status,
      reply,
    }: {
      id: string;
      status: string;
      reply?: string;
    }) => mallApi.moderateReview(id, status, reply),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setReviewAction(null);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });
  const decideInvoice = useMutation({
    mutationFn: ({
      id,
      status,
      invoice_url,
      note,
    }: {
      id: string;
      status: string;
      invoice_url?: string;
      note?: string;
    }) => mallApi.decideInvoice(id, status, invoice_url, note),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setInvoiceAction(null);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const decideReturn = useMutation({
    mutationFn: ({
      id,
      status,
      note,
      create_refund,
    }: {
      id: string;
      status: string;
      note?: string;
      create_refund?: boolean;
    }) => mallApi.decideReturn(id, { status, note, create_refund }),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setReturnAction(null);
      await invalidate();
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const returnColumns: ColumnsType<MallReturnRequest> = [
    { title: t("mall.orderId"), dataIndex: "order_id" },
    { title: t("mall.member"), dataIndex: "member_id" },
    { title: t("mall.quantity"), dataIndex: "quantity" },
    { title: t("mall.reason"), dataIndex: "reason", ellipsis: true },
    {
      title: t("mall.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{value}</Tag>,
    },
    {
      title: t("mall.createdAt"),
      dataIndex: "created_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
    {
      title: t("mall.actions"),
      key: "actions",
      render: (_, row) => {
        if (!can(permissions, "mall.refund.manage")) return null;
        const open = (status: string, createRefund = false) => {
          setReturnAction({ ret: row, status, createRefund });
          returnForm.setFieldsValue({ note: "", create_refund: createRefund });
        };
        if (row.status === "requested") {
          return (
            <Space size={0}>
              <Button type="link" onClick={() => open("approved")}>
                {t("mall.approve")}
              </Button>
              <Button type="link" danger onClick={() => open("rejected")}>
                {t("mall.reject")}
              </Button>
            </Space>
          );
        }
        if (row.status === "approved") {
          return (
            <Button type="link" onClick={() => open("received")}>
              {t("mall.receive")}
            </Button>
          );
        }
        if (row.status === "received") {
          return (
            <Button type="link" onClick={() => open("inspected", true)}>
              {t("mall.inspect")}
            </Button>
          );
        }
        return null;
      },
    },
  ];

  const reviewColumns: ColumnsType<MallReview> = [
    { title: t("mall.productId"), dataIndex: "product_id" },
    { title: t("mall.member"), dataIndex: "member_id" },
    {
      title: t("mall.rating"),
      dataIndex: "rating",
      render: (value: number) => "★".repeat(value),
    },
    { title: t("mall.reviewContent"), dataIndex: "content", ellipsis: true },
    {
      title: t("mall.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{value}</Tag>,
    },
    {
      title: t("mall.createdAt"),
      dataIndex: "created_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
    {
      title: t("mall.actions"),
      key: "actions",
      render: (_, row) =>
        canReview && row.status === "pending" ? (
          <Space size={0}>
            <Button
              type="link"
              onClick={() => {
                setReviewAction({ review: row, status: "approved" });
                reviewForm.setFieldsValue({ reply: "" });
              }}
            >
              {t("mall.approve")}
            </Button>
            <Button
              type="link"
              danger
              onClick={() => {
                setReviewAction({ review: row, status: "rejected" });
                reviewForm.setFieldsValue({ reply: "" });
              }}
            >
              {t("mall.reject")}
            </Button>
          </Space>
        ) : null,
    },
  ];

  const invoiceColumns: ColumnsType<MallInvoiceRequest> = [
    { title: t("mall.orderId"), dataIndex: "order_id" },
    { title: t("mall.member"), dataIndex: "member_id" },
    { title: t("mall.invoiceKind"), dataIndex: "kind" },
    { title: t("mall.invoiceTitle"), dataIndex: "title" },
    { title: t("mall.taxNo"), dataIndex: "tax_no", render: (v) => v || "-" },
    {
      title: t("mall.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{value}</Tag>,
    },
    {
      title: t("mall.createdAt"),
      dataIndex: "created_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
    {
      title: t("mall.actions"),
      key: "actions",
      render: (_, row) =>
        canInvoice && row.status === "requested" ? (
          <Space size={0}>
            <Button
              type="link"
              onClick={() => {
                setInvoiceAction({ invoice: row, status: "issued" });
                invoiceForm.setFieldsValue({ invoice_url: "", note: "" });
              }}
            >
              {t("mall.issue")}
            </Button>
            <Button
              type="link"
              danger
              onClick={() => {
                setInvoiceAction({ invoice: row, status: "rejected" });
                invoiceForm.setFieldsValue({ invoice_url: "", note: "" });
              }}
            >
              {t("mall.reject")}
            </Button>
          </Space>
        ) : null,
    },
  ];

  return (
    <Space direction="vertical" size="large" style={{ width: "100%" }}>
      <Card
        title={t("mall.returns")}
        extra={
          <Select
            allowClear
            placeholder={t("mall.status")}
            style={{ width: 160 }}
            options={["requested", "approved", "received", "inspected", "rejected"].map(
              (value) => ({ value, label: value }),
            )}
            onChange={(value) => setReturnStatus(value ?? "")}
          />
        }
      >
        <Table<MallReturnRequest>
          rowKey="id"
          loading={returnsQuery.isLoading}
          dataSource={returns}
          columns={returnColumns}
          pagination={{ pageSize: 20, showSizeChanger: false }}
        />
      </Card>

      <Card
        title={t("mall.reviews")}
        extra={
          <Select
            allowClear
            placeholder={t("mall.status")}
            style={{ width: 150 }}
            options={["pending", "approved", "rejected"].map((value) => ({
              value,
              label: value,
            }))}
            onChange={(value) => setReviewStatus(value ?? "")}
          />
        }
      >
        <Table<MallReview>
          rowKey="id"
          loading={reviewsQuery.isLoading}
          dataSource={reviews}
          columns={reviewColumns}
          pagination={{ pageSize: 20, showSizeChanger: false }}
        />
      </Card>

      <Card
        title={t("mall.invoices")}
        extra={
          <Select
            allowClear
            placeholder={t("mall.status")}
            style={{ width: 150 }}
            options={["requested", "issued", "rejected"].map((value) => ({
              value,
              label: value,
            }))}
            onChange={(value) => setInvoiceStatus(value ?? "")}
          />
        }
      >
        <Table<MallInvoiceRequest>
          rowKey="id"
          loading={invoicesQuery.isLoading}
          dataSource={invoices}
          columns={invoiceColumns}
          pagination={{ pageSize: 20, showSizeChanger: false }}
        />
      </Card>

      <Modal
        open={returnAction != null}
        title={`${t("mall.returns")} · ${returnAction?.status ?? ""}`}
        confirmLoading={decideReturn.isPending}
        onCancel={() => setReturnAction(null)}
        onOk={() =>
          void returnForm.validateFields().then((values) =>
            decideReturn.mutate({
              id: returnAction?.ret.id ?? "",
              status: returnAction?.status ?? "approved",
              note: values.note || undefined,
              create_refund: values.create_refund ?? false,
            }),
          )
        }
        destroyOnHidden
      >
        <Form form={returnForm} layout="vertical">
          <Form.Item name="note" label={t("mall.note")}>
            <Input.TextArea rows={3} />
          </Form.Item>
          {returnAction?.status === "inspected" ? (
            <Form.Item name="create_refund" valuePropName="checked">
              <Checkbox>{t("mall.returnRefund")}</Checkbox>
            </Form.Item>
          ) : null}
        </Form>
      </Modal>

      <Modal
        open={reviewAction != null}
        title={reviewAction?.status === "approved" ? t("mall.approve") : t("mall.reject")}
        confirmLoading={moderate.isPending}
        onCancel={() => setReviewAction(null)}
        onOk={() =>
          void reviewForm.validateFields().then((values) =>
            moderate.mutate({
              id: reviewAction?.review.id ?? "",
              status: reviewAction?.status ?? "approved",
              reply: values.reply || undefined,
            }),
          )
        }
        destroyOnHidden
      >
        <Form form={reviewForm} layout="vertical">
          <Form.Item name="reply" label={t("mall.reply")}>
            <Input.TextArea rows={3} />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        open={invoiceAction != null}
        title={invoiceAction?.status === "issued" ? t("mall.issue") : t("mall.reject")}
        confirmLoading={decideInvoice.isPending}
        onCancel={() => setInvoiceAction(null)}
        onOk={() =>
          void invoiceForm.validateFields().then((values) =>
            decideInvoice.mutate({
              id: invoiceAction?.invoice.id ?? "",
              status: invoiceAction?.status ?? "issued",
              invoice_url: values.invoice_url || undefined,
              note: values.note || undefined,
            }),
          )
        }
        destroyOnHidden
      >
        <Form form={invoiceForm} layout="vertical">
          <Form.Item name="invoice_url" label={t("mall.invoiceUrl")}>
            <Input />
          </Form.Item>
          <Form.Item name="note" label={t("mall.note")}>
            <Input.TextArea rows={3} />
          </Form.Item>
        </Form>
      </Modal>
    </Space>
  );
}
