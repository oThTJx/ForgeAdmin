import { formatDateTime, type LoginLogRow } from "@forge/admin-core";
import { ProTable, type ProColumns } from "@ant-design/pro-components";
import { App, Tag, Typography } from "antd";
import { useTranslation } from "react-i18next";
import { adminApi } from "../forge-client";

export function LoginLogsPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();

  const columns: ProColumns<LoginLogRow>[] = [
    { title: t("common.search"), dataIndex: "q", hideInTable: true },
    { title: t("loginLogs.username"), dataIndex: "username", hideInSearch: true },
    {
      title: t("loginLogs.result"),
      dataIndex: "success",
      hideInSearch: true,
      width: 110,
      render: (_, row) =>
        row.success ? (
          <Tag color="success">{t("loginLogs.success")}</Tag>
        ) : (
          <Tag color="error">{t("loginLogs.failed")}</Tag>
        ),
    },
    {
      title: t("common.message"),
      dataIndex: "message",
      hideInSearch: true,
      ellipsis: true,
      render: (_, row) => (
        <Typography.Text type="secondary">{row.message ?? "-"}</Typography.Text>
      ),
    },
    {
      title: t("loginLogs.entry"),
      dataIndex: "entry",
      hideInSearch: true,
      width: 120,
      render: (_, row) => (row.entry ? <Tag>{row.entry}</Tag> : "-"),
    },
    {
      title: t("common.time"),
      dataIndex: "at_unix",
      hideInSearch: true,
      width: 190,
      render: (_, row) => formatDateTime(row.at_unix, i18n.language as "zh-CN" | "en-US"),
    },
  ];

  return (
    <ProTable<LoginLogRow>
      headerTitle={t("loginLogs.title")}
      rowKey="id"
      columns={columns}
      search={{ labelWidth: "auto", defaultCollapsed: true }}
      options={{ density: false, reload: true, setting: true }}
      pagination={{ pageSize: 20, showSizeChanger: true }}
      request={async (params) => {
        const current = Number(params.current ?? 1);
        const limit = Number(params.pageSize ?? 20);
        try {
          const body = await adminApi.loginLogs({
            start: (current - 1) * limit,
            limit,
            q: params.q ? String(params.q) : undefined,
          });
          return { data: body.data ?? [], total: body.total ?? 0, success: true };
        } catch (error) {
          message.error((error as Error).message);
          return { data: [], total: 0, success: false };
        }
      }}
      cardBordered
    />
  );
}
