import { App, Button, Card, Table, Tabs, Tag, Typography } from "antd";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useCallback } from "react";
import { AdminPage } from "@/components/AdminPage";
import { adminApi } from "@/forge-client";
import { adminQueryKeys } from "@/admin/query/keys";
import { useAsyncResource } from "@/shell/use-async-resource";

type Row = Record<string, unknown>;

function AttemptsPanel() {
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const resource = useAsyncResource(
    adminQueryKeys.payment.attempts(),
    useCallback(async () => (await adminApi.payment.attempts()).data ?? [], []),
    [] as Row[],
    { onError: message.error },
  );
  const reconcile = useMutation({
    mutationFn: (attemptId: string) => adminApi.payment.reconcile(attemptId),
    onSuccess: async () => {
      message.success("Reconciled");
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.attempts() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });
  return (
    <Card title="Payment attempts">
      <Table<Row>
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: "Attempt", dataIndex: "id" },
          { title: "Payable", dataIndex: "payable_id" },
          { title: "Method", dataIndex: "method_id" },
          { title: "Scene", dataIndex: "scene" },
          {
            title: "Amount",
            dataIndex: "amount_minor",
            render: (value, row) => `${value} ${row.currency ?? ""}`,
          },
          { title: "Status", dataIndex: "status", render: (value) => <Tag>{String(value)}</Tag> },
          {
            title: "",
            width: 120,
            render: (_, row) =>
              ["pending", "unknown"].includes(String(row.status)) ? (
                <Button
                  type="link"
                  loading={reconcile.isPending && reconcile.variables === row.id}
                  onClick={() => reconcile.mutate(String(row.id))}
                >
                  Reconcile
                </Button>
              ) : null,
          },
        ]}
      />
    </Card>
  );
}

function NotificationsPanel() {
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const resource = useAsyncResource(
    adminQueryKeys.payment.notifications(),
    useCallback(async () => (await adminApi.payment.notifications()).data ?? [], []),
    [] as Row[],
    { onError: message.error },
  );
  const redrive = useMutation({
    mutationFn: (notificationId: string) =>
      adminApi.payment.redriveNotification(notificationId),
    onSuccess: async () => {
      message.success("Settlement redrive enqueued");
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.notifications() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });
  return (
    <Card title="Notifications">
      <Typography.Paragraph type="secondary">
        Raw callback bodies are never shown. Only the digest, normalized fields, verification and
        processing outcome are exposed.
      </Typography.Paragraph>
      <Table<Row>
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: "Notification", dataIndex: "id" },
          { title: "Provider event", dataIndex: "provider_event_id" },
          { title: "Attempt", dataIndex: "attempt_id" },
          { title: "Status", dataIndex: "status", render: (value) => <Tag>{String(value)}</Tag> },
          { title: "Payload SHA-256", dataIndex: "payload_sha256", ellipsis: true },
          { title: "Error", dataIndex: "error_code" },
          {
            title: "",
            width: 110,
            render: (_, row) =>
              row.status === "applied" ? (
                <Button
                  type="link"
                  loading={redrive.isPending && redrive.variables === row.id}
                  onClick={() => redrive.mutate(String(row.id))}
                >
                  Redrive
                </Button>
              ) : null,
          },
        ]}
      />
    </Card>
  );
}

function RefundsPanel() {
  const { message } = App.useApp();
  const resource = useAsyncResource(
    adminQueryKeys.payment.refunds(),
    useCallback(async () => (await adminApi.payment.refunds()).data ?? [], []),
    [] as Row[],
    { onError: message.error },
  );
  return (
    <Card title="Refunds">
      <Table<Row>
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: "Refund", dataIndex: "id" },
          { title: "Attempt", dataIndex: "attempt_id" },
          { title: "Merchant refund no.", dataIndex: "out_refund_no" },
          {
            title: "Amount",
            dataIndex: "amount_minor",
            render: (value, row) => `${value} ${row.currency ?? ""}`,
          },
          { title: "Status", dataIndex: "status", render: (value) => <Tag>{String(value)}</Tag> },
          { title: "Provider refund ID", dataIndex: "provider_refund_id" },
        ]}
      />
    </Card>
  );
}

export function PaymentOperationsPage() {
  return (
    <AdminPage>
      <Tabs
        items={[
          { key: "attempts", label: "Attempts", children: <AttemptsPanel /> },
          { key: "notifications", label: "Notifications", children: <NotificationsPanel /> },
          { key: "refunds", label: "Refunds", children: <RefundsPanel /> },
        ]}
      />
    </AdminPage>
  );
}
