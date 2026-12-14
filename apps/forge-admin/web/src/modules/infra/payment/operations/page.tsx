import { ReloadOutlined } from "@ant-design/icons";
import { App, Button, Table, Tabs, Tag } from "antd";
import { useIsFetching, useMutation, useQueryClient } from "@tanstack/react-query";
import { useCallback, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { adminQueryKeys } from "@/core/query/keys";
import { adminApi } from "@/runtime/forge-client";
import { useAsyncResource } from "@/runtime/use-async-resource";
import type {
  PaymentAttemptRow,
  PaymentNotificationRow,
  PaymentRefundRow,
} from "@/core/http/payment-types";

function OperationsSurface({
  hint,
  children,
}: {
  hint?: string;
  children: ReactNode;
}) {
  return (
    <div className="fa-card fa-table-card">
      {hint ? <p className="fa-payment-panel-hint">{hint}</p> : null}
      {children}
    </div>
  );
}

function AttemptsPanel() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const resource = useAsyncResource(
    adminQueryKeys.payment.attempts(),
    useCallback(async () => (await adminApi.payment.attempts()).data, []),
    [] as PaymentAttemptRow[],
    { onError: message.error },
  );
  const reconcile = useMutation({
    mutationFn: (attemptId: string) => adminApi.payment.reconcile(attemptId),
    onSuccess: async () => {
      message.success(t("payment.messages.reconciled"));
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.attempts() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });
  return (
    <OperationsSurface>
      <Table<PaymentAttemptRow>
        className="fa-protable"
        scroll={{ x: "max-content" }}
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: t("payment.operations.attempts.columns.attempt"), dataIndex: "id" },
          { title: t("payment.operations.attempts.columns.payable"), dataIndex: "payable_id" },
          { title: t("payment.operations.attempts.columns.method"), dataIndex: "method_id" },
          { title: t("payment.operations.attempts.columns.scene"), dataIndex: "scene" },
          {
            title: t("payment.operations.attempts.columns.amount"),
            dataIndex: "amount_minor",
            render: (value, row) => `${value} ${row.currency ?? ""}`,
          },
          {
            title: t("payment.operations.attempts.columns.status"),
            dataIndex: "status",
            render: (value) => (
              <Tag color={statusColor(String(value))}>
                {t(`payment.status.${String(value)}`, { defaultValue: String(value) })}
              </Tag>
            ),
          },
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
                  {t("payment.operations.attempts.reconcile")}
                </Button>
              ) : null,
          },
        ]}
      />
    </OperationsSurface>
  );
}

function NotificationsPanel() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const resource = useAsyncResource(
    adminQueryKeys.payment.notifications(),
    useCallback(async () => (await adminApi.payment.notifications()).data, []),
    [] as PaymentNotificationRow[],
    { onError: message.error },
  );
  const redrive = useMutation({
    mutationFn: (notificationId: string) =>
      adminApi.payment.redriveNotification(notificationId),
    onSuccess: async () => {
      message.success(t("payment.messages.redriveQueued"));
      await queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.notifications() });
    },
    onError: (error) => message.error(error instanceof Error ? error.message : String(error)),
  });
  return (
    <OperationsSurface hint={t("payment.operations.notifications.hint")}>
      <Table<PaymentNotificationRow>
        className="fa-protable"
        scroll={{ x: "max-content" }}
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          {
            title: t("payment.operations.notifications.columns.notification"),
            dataIndex: "id",
          },
          {
            title: t("payment.operations.notifications.columns.providerEvent"),
            dataIndex: "provider_event_id",
          },
          {
            title: t("payment.operations.notifications.columns.attempt"),
            dataIndex: "attempt_id",
          },
          {
            title: t("payment.operations.notifications.columns.status"),
            dataIndex: "status",
            render: (value) => (
              <Tag color={statusColor(String(value))}>
                {t(`payment.status.${String(value)}`, { defaultValue: String(value) })}
              </Tag>
            ),
          },
          {
            title: t("payment.operations.notifications.columns.payload"),
            dataIndex: "payload_sha256",
            ellipsis: true,
          },
          {
            title: t("payment.operations.notifications.columns.error"),
            dataIndex: "error_code",
          },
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
                  {t("payment.operations.notifications.redrive")}
                </Button>
              ) : null,
          },
        ]}
      />
    </OperationsSurface>
  );
}

function RefundsPanel() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const resource = useAsyncResource(
    adminQueryKeys.payment.refunds(),
    useCallback(async () => (await adminApi.payment.refunds()).data, []),
    [] as PaymentRefundRow[],
    { onError: message.error },
  );
  return (
    <OperationsSurface>
      <Table<PaymentRefundRow>
        className="fa-protable"
        scroll={{ x: "max-content" }}
        rowKey="id"
        loading={resource.loading}
        dataSource={resource.data}
        pagination={false}
        columns={[
          { title: t("payment.operations.refunds.columns.refund"), dataIndex: "id" },
          { title: t("payment.operations.refunds.columns.attempt"), dataIndex: "attempt_id" },
          {
            title: t("payment.operations.refunds.columns.outRefundNo"),
            dataIndex: "out_refund_no",
          },
          {
            title: t("payment.operations.refunds.columns.amount"),
            dataIndex: "amount_minor",
            render: (value, row) => `${value} ${row.currency ?? ""}`,
          },
          {
            title: t("payment.operations.refunds.columns.status"),
            dataIndex: "status",
            render: (value) => (
              <Tag color={statusColor(String(value))}>
                {t(`payment.status.${String(value)}`, { defaultValue: String(value) })}
              </Tag>
            ),
          },
          {
            title: t("payment.operations.refunds.columns.providerRefundId"),
            dataIndex: "provider_refund_id",
          },
        ]}
      />
    </OperationsSurface>
  );
}

function statusColor(status: string): string | undefined {
  switch (status) {
    case "paid":
    case "succeeded":
    case "verified":
    case "applied":
    case "refunded":
      return "green";
    case "failed":
    case "rejected":
    case "closed":
    case "expired":
    case "orphaned":
      return "red";
    case "pending":
    case "submitting":
    case "refunding":
    case "partially_refunded":
    case "duplicate":
      return "gold";
    default:
      return undefined;
  }
}

export default function PaymentOperationsPage() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const fetching = useIsFetching({ queryKey: adminQueryKeys.payment.all() }) > 0;
  return (
    <AdminPage
      title={t("payment.operationsTitle")}
      extra={
        <Button
          icon={<ReloadOutlined />}
          loading={fetching}
          onClick={() =>
            void queryClient.invalidateQueries({ queryKey: adminQueryKeys.payment.all() })
          }
        >
          {t("common.refresh")}
        </Button>
      }
    >
      <Tabs
        items={[
          {
            key: "attempts",
            label: t("payment.operations.attempts.tab"),
            children: <AttemptsPanel />,
          },
          {
            key: "notifications",
            label: t("payment.operations.notifications.tab"),
            children: <NotificationsPanel />,
          },
          {
            key: "refunds",
            label: t("payment.operations.refunds.tab"),
            children: <RefundsPanel />,
          },
        ]}
      />
    </AdminPage>
  );
}
