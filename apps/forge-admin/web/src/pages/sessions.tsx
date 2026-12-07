import { LogoutOutlined, ReloadOutlined } from "@ant-design/icons";
import { formatDateTime, hasPermission, type SessionRow } from "@/admin";
import { App, Button, Popconfirm, Table, Tag, Tooltip, Typography } from "antd";
import { useGetIdentity } from "@refinedev/core";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import { adminApi } from "../forge-client";

export function SessionsPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const { data: identity } = useGetIdentity<{ permissions?: string[] }>();
  const permissions = identity?.permissions ?? [];
  const allowKick = hasPermission(permissions, "system.session", "kick");
  const [rows, setRows] = useState<SessionRow[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.sessions();
      setRows(body.data ?? []);
      setLoadError(null);
    } catch (error) {
      setLoadError((error as Error).message);
      message.error((error as Error).message);
    } finally {
      setLoading(false);
    }
  }, [message]);

  useEffect(() => {
    void load();
  }, [load]);

  const kick = async (id: string) => {
    try {
      await adminApi.kickSession(id);
      message.success(t("common.kicked"));
      await load();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  return (
    <AdminPage
      title={t("sessions.title")}
      subtitle={`${t("sessions.created")} / ${t("sessions.expires")}`}
      extra={
        <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
          {t("common.refresh")}
        </Button>
      }
    >
      <div className="fa-card fa-table-card">
        <Table<SessionRow>
          className="fa-protable"
          rowKey="id"
          loading={loading}
          dataSource={rows}
          pagination={false}
          scroll={rows.length ? { x: 820 } : undefined}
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
            emptyText: (
              loadError ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={loadError}
                  action={<Button onClick={() => void load()}>{t("common.retry")}</Button>}
                />
              ) : (
                <AdminState
                  title={t("states.noRecordsTitle")}
                  description={t("sessions.emptyBody")}
                />
              )
            ),
          }}
        />
      </div>
    </AdminPage>
  );
}
