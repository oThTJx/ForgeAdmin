import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Alert,
  App,
  Button,
  Card,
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
import type { MallRefund } from "@/core/http/mall-api";
import { can, money, statusColor, mallStatusLabel, mallStatusOptions } from "./shared";

export function RefundsTab() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const permissions = useIdentity().data?.permissions ?? [];
  const canDecide = can(permissions, "mall.refund.manage");

  const [status, setStatus] = useState("");
  const [page, setPage] = useState(1);
  const [target, setTarget] = useState<MallRefund | null>(null);
  const [approve, setApprove] = useState(true);
  const [decideForm] = Form.useForm<{ note?: string }>();

  const refundsQuery = useQuery({
    queryKey: adminQueryKeys.mall.refunds(status, page),
    queryFn: () => mallApi.refunds(status || undefined, page, 20),
  });
  const refunds = refundsQuery.data?.data ?? [];

  const decide = useMutation({
    mutationFn: ({ id, approve, note }: { id: string; approve: boolean; note?: string }) =>
      mallApi.decideRefund(id, approve, note),
    onSuccess: async () => {
      message.success(t("mall.saved"));
      setTarget(null);
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.mall.all() });
    },
    onError: (error: unknown) => message.error(String(error)),
  });

  const columns: ColumnsType<MallRefund> = [
    { title: t("mall.orderId"), dataIndex: "order_id" },
    {
      title: t("mall.amount"),
      dataIndex: "amount_cents",
      render: (value: number, row) => money(value, row.currency),
    },
    { title: t("mall.quantity"), dataIndex: "quantity", render: (v) => v ?? "-" },
    { title: t("mall.reason"), dataIndex: "reason" },
    {
      title: t("mall.status"),
      dataIndex: "status",
      render: (value: string) => <Tag color={statusColor(value)}>{mallStatusLabel(t, value)}</Tag>,
    },
    { title: t("mall.operator"), dataIndex: "operator", render: (v) => v || "-" },
    {
      title: t("mall.createdAt"),
      dataIndex: "created_at_unix_ms",
      render: (value: number) => formatDateTime(value),
    },
    {
      title: t("mall.actions"),
      key: "actions",
      render: (_, row) =>
        canDecide && row.status === "pending" ? (
          <Space size={0}>
            <Button
              type="link"
              onClick={() => {
                setTarget(row);
                setApprove(true);
                decideForm.setFieldsValue({ note: "" });
              }}
            >
              {t("mall.approve")}
            </Button>
            <Button
              type="link"
              danger
              onClick={() => {
                setTarget(row);
                setApprove(false);
                decideForm.setFieldsValue({ note: "" });
              }}
            >
              {t("mall.reject")}
            </Button>
          </Space>
        ) : null,
    },
  ];

  return (
    <Card className="fa-card" title={t("mall.refunds")}>
      <Space wrap style={{ marginBottom: 16 }}>
        <Select
          allowClear
          placeholder={t("mall.status")}
          style={{ width: 160 }}
          options={mallStatusOptions(t, ["pending", "completed", "rejected"])}
          onChange={(value) => {
            setPage(1);
            setStatus(value ?? "");
          }}
        />
      </Space>
      {refundsQuery.isError ? (
        <Alert
          type="error"
          showIcon
          title={String(refundsQuery.error)}
          style={{ marginBottom: 16 }}
        />
      ) : null}
      <Table<MallRefund>
        rowKey="id"
        loading={refundsQuery.isLoading}
        dataSource={refunds}
        columns={columns}
        pagination={{
          current: page,
          pageSize: 20,
          total: refundsQuery.data?.total ?? 0,
          showSizeChanger: false,
          onChange: setPage,
        }}
      />

      <Modal
        open={target != null}
        title={approve ? t("mall.approve") : t("mall.reject")}
        confirmLoading={decide.isPending}
        onCancel={() => setTarget(null)}
        onOk={() =>
          void decideForm.validateFields().then((values) =>
            decide.mutate({
              id: target?.id ?? "",
              approve,
              note: values.note || undefined,
            }),
          )
        }
        forceRender
      >
        <Form form={decideForm} layout="vertical">
          <Form.Item name="note" label={t("mall.note")}>
            <Input.TextArea rows={3} />
          </Form.Item>
        </Form>
      </Modal>
    </Card>
  );
}
