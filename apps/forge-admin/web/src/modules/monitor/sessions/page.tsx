import { LogoutOutlined, ReloadOutlined } from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import { formatDateTime } from "@/core/platform/format";
import { type SessionRow } from "@/core/platform/types";
import { hasPermission } from "@/core/resources/resource-registry";
import { adminQueryKeys } from "@/core/query/keys";
import { USER_SELECT_EDITOR } from "@/core/crud/presets";
import { useAsyncLabels } from "@/core/crud/use-async-labels";
import { App, Button, Popconfirm, Space, Table, Tag, Tooltip, Typography } from "antd";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { TenantFilter } from "@/ui/TenantFilter";
import { AdminState } from "@/ui/AdminState";
import { adminApi } from "@/runtime/forge-client";
import { ListSurfacePending } from "@/ui/list-surface";
import { tableLoading } from "@/runtime/table-loading";
import { useAsyncResource } from "@/runtime/use-async-resource";

export default function SessionsPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const { data: identity } = useIdentity();
  const permissions = identity?.permissions ?? [];
  const allowKick = hasPermission(permissions, "system.session", "kick");
  const [tenantId, setTenantId] = useState<string | undefined>(undefined);
  const resource = useAsyncResource(
    adminQueryKeys.sessions.list(tenantId ? { tenant_id: tenantId } : {}),
    useCallback(() => adminApi.sessions(tenantId), [tenantId]),
    { data: [] as SessionRow[] },
    { onError: (text) => message.error(text) },
  );
  const rows = resource.data.data ?? [];
  const userLabels = useAsyncLabels(
    USER_SELECT_EDITOR,
    rows.map((row) => row.user_id),
  );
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
        <Space size={8}>
          <TenantFilter value={tenantId} onChange={setTenantId} />
        <Button
          icon={<ReloadOutlined />}
          loading={resource.loading}
          onClick={() => void resource.reload()}
        >
          {t("common.refresh")}
        </Button>
        </Space>
      }
    >
      <div className="fa-card fa-table-card">
        <Table<SessionRow>
          className="fa-protable"
          rowKey="id"
          loading={tableLoading(
            resource.loading,
            resource.initialLoading && !hasRows,
          )}
          dataSource={rows}
          pagination={false}
          scroll={{ x: "max-content" }}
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
            {
              title: t("sessions.user"),
              dataIndex: "user_id",
              ellipsis: true,
              render: (value?: string) => (value ? userLabels.get(value) ?? value : "-"),
            },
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
            emptyText:
              resource.initialLoading && !hasRows ? (
                <ListSurfacePending />
              ) : resource.error ? (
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
          }}
        />
      </div>
    </AdminPage>
  );
}
