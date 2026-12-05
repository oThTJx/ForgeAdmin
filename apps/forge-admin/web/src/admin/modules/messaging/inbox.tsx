import { ReloadOutlined } from "@ant-design/icons";
import { timeAgo, type NotificationRow } from "@/admin";
import { PageContainer } from "@ant-design/pro-components";
import { App, Button, Card, Empty, Space, Table, Tag, Typography } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { adminApi } from "../../../forge-client";

const LEVEL_COLOR: Record<string, string> = {
  success: "green",
  warning: "orange",
  info: "blue",
};

export function MessagingInboxPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const navigate = useNavigate();
  const [rows, setRows] = useState<NotificationRow[]>([]);
  const [total, setTotal] = useState(0);
  const [unread, setUnread] = useState(0);
  const [loading, setLoading] = useState(false);
  const [unreadOnly, setUnreadOnly] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.messagingInbox({
        start: 0,
        limit: 100,
        unreadOnly,
      });
      setRows(body.data ?? []);
      setTotal(body.total ?? 0);
      setUnread(body.unread ?? 0);
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setLoading(false);
    }
  }, [message, unreadOnly]);

  useEffect(() => {
    void load();
  }, [load]);

  const openRow = async (row: NotificationRow) => {
    if (!row.read_at_unix) {
      try {
        await adminApi.markMessagingInboxRead([row.id]);
      } catch {
        /* reconcile */
      }
      void load();
    }
    if (row.link) navigate(row.link);
  };

  return (
    <PageContainer
      header={{
        title: t("messaging.inboxTitle"),
        subTitle: t("messaging.inboxSub", { total, unread }),
        extra: [
          <Button
            key="filter"
            type={unreadOnly ? "primary" : "default"}
            onClick={() => setUnreadOnly((v) => !v)}
          >
            {t("notifications.unread")}
          </Button>,
          <Button
            key="readAll"
            disabled={!unread}
            onClick={() => {
              void adminApi.markAllMessagingInboxRead().then(() => {
                message.success(t("notifications.markAllRead"));
                void load();
              });
            }}
          >
            {t("notifications.markAllRead")}
          </Button>,
          <Button key="refresh" icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
            {t("common.refresh")}
          </Button>,
        ],
      }}
    >
      <Card variant="borderless" className="fa-card">
        <Table<NotificationRow>
          rowKey="id"
          loading={loading}
          dataSource={rows}
          locale={{
            emptyText: (
              <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={t("notifications.empty")} />
            ),
          }}
          pagination={false}
          onRow={(row) => ({
            onClick: () => void openRow(row),
            style: { cursor: "pointer" },
          })}
          columns={[
            {
              title: t("messaging.level"),
              dataIndex: "level",
              width: 100,
              render: (level: string) => (
                <Tag color={LEVEL_COLOR[level] ?? "blue"} bordered={false}>
                  {level || "info"}
                </Tag>
              ),
            },
            {
              title: t("messaging.title"),
              dataIndex: "title",
              render: (title: string, row) => (
                <Space>
                  {!row.read_at_unix ? (
                    <Typography.Text type="danger">•</Typography.Text>
                  ) : null}
                  <Typography.Text strong={!row.read_at_unix}>{title}</Typography.Text>
                </Space>
              ),
            },
            {
              title: t("messaging.body"),
              dataIndex: "body",
              ellipsis: true,
            },
            {
              title: t("common.time"),
              dataIndex: "created_at_unix",
              width: 160,
              render: (ts?: number) =>
                ts ? timeAgo(ts, i18n.language as "zh-CN" | "en-US") : "—",
            },
          ]}
        />
      </Card>
    </PageContainer>
  );
}
