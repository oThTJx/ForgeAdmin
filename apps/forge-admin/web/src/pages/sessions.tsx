import { LogoutOutlined, ReloadOutlined } from "@ant-design/icons";
import { formatDateTime, type SessionRow } from "@forge/admin-core";
import { PageContainer } from "@ant-design/pro-components";
import { App, Button, Card, Popconfirm, Table, Tag, Tooltip, Typography } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { adminApi } from "../forge-client";

export function SessionsPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const [rows, setRows] = useState<SessionRow[]>([]);
  const [loading, setLoading] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.sessions();
      setRows(body.data ?? []);
    } catch (error) {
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
    <PageContainer
      header={{
        title: t("sessions.title"),
        subTitle: t("sessions.created") + " / " + t("sessions.expires"),
        extra: [
          <Button key="refresh" icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
            {t("common.refresh")}
          </Button>,
        ],
      }}
    >
      <Card variant="borderless" className="fa-card">
        <Table<SessionRow>
          rowKey="id"
          loading={loading}
          dataSource={rows}
          pagination={false}
          scroll={{ x: 820 }}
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
            { title: "perm_version", dataIndex: "perm_version", width: 120 },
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
              render: (_, row) => (
                <Popconfirm
                  title={t("sessions.kick") + "?"}
                  onConfirm={() => void kick(String(row.id))}
                >
                  <Button danger size="small" icon={<LogoutOutlined />}>
                    {t("sessions.kick")}
                  </Button>
                </Popconfirm>
              ),
            },
          ]}
          locale={{ emptyText: t("common.noData") }}
        />
      </Card>
    </PageContainer>
  );
}
