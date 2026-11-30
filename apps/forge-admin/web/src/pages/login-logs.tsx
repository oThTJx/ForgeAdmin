import { ProTable, type ProColumns } from "@ant-design/pro-components";
import { Tag, message } from "antd";
import { useTranslation } from "react-i18next";
import { api } from "../api";

type Row = Record<string, unknown>;

export function LoginLogsPage() {
  const { t } = useTranslation();
  const columns: ProColumns<Row>[] = [
    { title: t("common.search"), dataIndex: "q", hideInTable: true },
    { title: t("loginLogs.username"), dataIndex: "username", hideInSearch: true },
    {
      title: t("loginLogs.result"),
      dataIndex: "success",
      hideInSearch: true,
      render: (_, r) =>
        r.success ? (
          <Tag color="green">{t("loginLogs.success")}</Tag>
        ) : (
          <Tag color="red">{t("loginLogs.failed")}</Tag>
        ),
    },
    {
      title: t("common.message"),
      dataIndex: "message",
      hideInSearch: true,
      ellipsis: true,
    },
    { title: t("loginLogs.entry"), dataIndex: "entry", hideInSearch: true },
    { title: t("common.time"), dataIndex: "at_unix", hideInSearch: true },
  ];

  return (
    <ProTable<Row>
      headerTitle={t("loginLogs.title")}
      rowKey={(r) => String(r.id)}
      columns={columns}
      search={{ labelWidth: "auto" }}
      pagination={{ pageSize: 20, showSizeChanger: true }}
      options={{ density: true, reload: true, setting: true }}
      cardBordered
      request={async (params) => {
        const current = Number(params.current ?? 1);
        const pageSize = Number(params.pageSize ?? 20);
        const qs = new URLSearchParams();
        qs.set("_start", String((current - 1) * pageSize));
        qs.set("_end", String(current * pageSize));
        if (params.q) qs.set("q", String(params.q));
        try {
          const body = await api<{ data: Row[]; total: number }>(
            `/admin/login-logs?${qs.toString()}`,
          );
          return { data: body.data ?? [], total: body.total ?? 0, success: true };
        } catch (e) {
          message.error((e as Error).message);
          return { data: [], total: 0, success: false };
        }
      }}
    />
  );
}
