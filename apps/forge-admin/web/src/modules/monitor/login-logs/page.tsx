import { formatDateTime } from "@/core/platform/format";
import { defaultProTableOptions } from "@/core/platform/table-ux";
import { type LoginLogRow } from "@/core/platform/types";
import { adminQueryKeys } from "@/core/query/keys";
import { useProTableCache } from "@/core/query/pro-table";
import { ProTable, type ActionType, type ProColumns } from "@ant-design/pro-components";
import { App, Button, Tag, Typography } from "antd";
import { useCallback, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminState } from "@/ui/AdminState";
import { adminApi } from "@/runtime/forge-client";

type LoginLogInput = {
  start: number;
  limit: number;
  q?: string;
};

export default function LoginLogsPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const actionRef = useRef<ActionType>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const selectLoginLogInput = useCallback(
    (params: Record<string, unknown>): LoginLogInput => {
      const current = Number(params.current ?? 1);
      const limit = Number(params.pageSize ?? 20);
      return {
        start: (current - 1) * limit,
        limit,
        q: params.q ? String(params.q) : undefined,
      };
    },
    [],
  );
  const loadLoginLogPage = useCallback(async (input: LoginLogInput) => {
    const body = await adminApi.loginLogs(input);
    return {
      data: body.data ?? [],
      total: body.total ?? 0,
    };
  }, []);
  const {
    request: requestLoginLogPage,
    clearForReload: clearLoginLogPages,
  } = useProTableCache<Record<string, unknown>, LoginLogInput, LoginLogRow>({
    keyPrefix: adminQueryKeys.loginLogs.list,
    selectInput: selectLoginLogInput,
    load: loadLoginLogPage,
  });
  const reloadLoginLogs = useCallback(async () => {
    clearLoginLogPages();
    await actionRef.current?.reload();
  }, [clearLoginLogPages]);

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
      className="fa-protable fa-data-page"
      actionRef={actionRef}
      headerTitle={
        <div className="fa-table-title">
          <span>{t("loginLogs.title")}</span>
        </div>
      }
      cardProps={{ className: "fa-data-card" }}
      rowKey="id"
      columns={columns}
      search={{ labelWidth: "auto", defaultCollapsed: true }}
      options={defaultProTableOptions({
        reload: () => {
          void reloadLoginLogs();
        },
      })}
      pagination={{ pageSize: 20, showSizeChanger: true, showTotal: (total) => t("common.total", { total }) }}
      request={async (params) => {
        try {
          const page = await requestLoginLogPage(
            params as Record<string, unknown>,
          );
          setLoadError(null);
          return { ...page, success: true };
        } catch (error) {
          setLoadError((error as Error).message);
          message.error((error as Error).message);
          return { data: [], total: 0, success: false };
        }
      }}
      cardBordered
      locale={{
        emptyText: loadError ? (
          <AdminState
            tone="error"
            title={t("common.loadFailed")}
            description={loadError}
            action={
              <Button
                type="primary"
                onClick={() => {
                  setLoadError(null);
                  void reloadLoginLogs();
                }}
              >
                {t("common.retry")}
              </Button>
            }
          />
        ) : (
          <AdminState
            title={t("states.noRecordsTitle")}
            description={t("loginLogs.emptyBody")}
          />
        ),
      }}
    />
  );
}
