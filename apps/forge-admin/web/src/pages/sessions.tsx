import { LogoutOutlined, ReloadOutlined } from "@ant-design/icons";
import { formatDateTime, hasPermission, type SessionRow } from "@/admin";
import { App, Button, Popconfirm, Table, Tag, Tooltip, Typography } from "antd";
import { useGetIdentity } from "@refinedev/core";
import { useCallback } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import { adminApi } from "../forge-client";
import {
  listSurfaceBodyScrollY,
  listSurfaceEmptyText,
  listSurfaceSlotStyle,
} from "../shell/list-surface";
import { tableLoading } from "../shell/table-loading";
import { useAsyncResource } from "../shell/use-async-resource";

export function SessionsPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const { data: identity } = useGetIdentity<{ permissions?: string[] }>();
  const permissions = identity?.permissions ?? [];
  const allowKick = hasPermission(permissions, "system.session", "kick");
  const resource = useAsyncResource(
    useCallback(() => adminApi.sessions(), []),
    { data: [] as SessionRow[] },
    { onError: (text) => message.error(text), cacheKey: "sessions:list" },
  );
  const rows = resource.data.data ?? [];
  const hasRows = rows.length > 0;

  const kick = async (id: string) => {
    try {
      await adminApi.kickSession(id);
      message.success(t("common.kicked"));
      await resource.reload();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  return (
    <AdminPage
      title={t("sessions.title")}
      subtitle={`${t("sessions.created")} / ${t("sessions.expires")}`}
      extra={
        <Button
          icon={<ReloadOutlined />}
          loading={resource.loading}
          onClick={() => void resource.reload()}
        >
          {t("common.refresh")}
        </Button>
      }
    >
      <div className="fa-card fa-table-card">
        <Table<SessionRow>
          className="fa-protable fa-table-scroll-x"
          rowKey="id"
          loading={tableLoading(resource.loading, hasRows)}
          dataSource={rows}
          pagination={false}
          scroll={{ x: "max-content", y: listSurfaceBodyScrollY() }}
          style={listSurfaceSlotStyle()}
          columns={[
            {
              title: t("sessions.session"),
              dataIndex: "id",
              render: (value: string) => (
                <Tooltip title={value}>
                  <Typography.Text code>{String(value).slice(0, 8)}…</Typography.Text>
                </Tooltip>
              ),
            },
            { title: t("sessions.user"), dataIndex: "user_id", ellipsis: true },
            {
              title: t("sessions.entry"),
              dataIndex: "entry_id",
              render: (value?: string) => (value ? <Tag>{value}</Tag> : "-"),
            },
            { title: t("sessions.permVersion"), dataIndex: "perm_version", width: 140 },
            {
              title: t("sessions.created"),
              dataIndex: "created_at_unix",
              render: (value?: number) => formatDateTime(value, i18n.language as "zh-CN" | "en-US"),
            },
            {
              title: t("sessions.expires"),
              dataIndex: "expires_at_unix",
              render: (value?: number) => formatDateTime(value, i18n.language as "zh-CN" | "en-US"),
            },
            {
              title: t("common.operations"),
              width: 140,
              render: (_, row) =>
                allowKick ? (
                  <Popconfirm
                    title={t("sessions.kick") + "?"}
                    okText={t("sessions.kick")}
                    okButtonProps={{ danger: true }}
                    onConfirm={() => void kick(String(row.id))}
                  >
                    <Button danger size="small" icon={<LogoutOutlined />}>
                      {t("sessions.kick")}
                    </Button>
                  </Popconfirm>
                ) : null,
            },
          ]}
          locale={{
            emptyText: listSurfaceEmptyText({
              pending: resource.initialLoading && !hasRows,
              content: resource.error ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={resource.error}
                  action={
                    <Button onClick={() => void resource.reload()}>{t("common.retry")}</Button>
                  }
                />
              ) : (
                <AdminState
                  title={t("states.noRecordsTitle")}
                  description={t("sessions.emptyBody")}
                />
              ),
            }),
          }}
        />
      </div>
    </AdminPage>
  );
}
