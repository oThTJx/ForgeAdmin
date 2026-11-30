import { BellOutlined } from "@ant-design/icons";
import { Badge, Button, Empty, List, Popover, Typography } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { api } from "../api";

type NotificationRow = {
  id: string;
  title: string;
  body: string;
  level: string;
  link?: string | null;
  read_at_unix?: number | null;
};

export function NotificationBell() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [rows, setRows] = useState<NotificationRow[]>([]);
  const [unread, setUnread] = useState(0);
  const [open, setOpen] = useState(false);

  const load = useCallback(async () => {
    try {
      const body = await api<{ data: NotificationRow[]; unread: number }>(
        "/admin/notifications?_start=0&_limit=8",
      );
      setRows(body.data ?? []);
      setUnread(body.unread ?? 0);
    } catch {
      /* the bell must never break the shell */
    }
  }, []);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 60_000);
    return () => window.clearInterval(timer);
  }, [load]);

  const openItem = async (row: NotificationRow) => {
    if (!row.read_at_unix) {
      try {
        await api("/admin/notifications/read", {
          method: "POST",
          body: JSON.stringify({ ids: [row.id] }),
        });
      } catch {
        /* keep the row visible; refresh below reconciles */
      }
      void load();
    }
    if (row.link) {
      setOpen(false);
      navigate(row.link);
    }
  };

  const readAll = async () => {
    try {
      await api("/admin/notifications/read-all", { method: "POST" });
    } finally {
      void load();
    }
  };

  const content = (
    <div style={{ width: 340 }}>
      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          marginBottom: 8,
        }}
      >
        <Typography.Text strong>{t("layout.notifications")}</Typography.Text>
        <Button type="link" size="small" disabled={!unread} onClick={() => void readAll()}>
          {t("notifications.markAllRead")}
        </Button>
      </div>
      <List
        size="small"
        dataSource={rows}
        locale={{
          emptyText: (
            <Empty
              image={Empty.PRESENTED_IMAGE_SIMPLE}
              description={t("notifications.empty")}
            />
          ),
        }}
        renderItem={(row) => (
          <List.Item
            style={{
              cursor: row.link ? "pointer" : "default",
              opacity: row.read_at_unix ? 0.6 : 1,
            }}
            onClick={() => void openItem(row)}
          >
            <List.Item.Meta
              title={row.title}
              description={<span style={{ whiteSpace: "pre-wrap" }}>{row.body}</span>}
            />
          </List.Item>
        )}
      />
    </div>
  );

  return (
    <Popover
      content={content}
      trigger="click"
      open={open}
      placement="bottomRight"
      onOpenChange={(next) => {
        setOpen(next);
        if (next) void load();
      }}
    >
      <Badge count={unread} size="small" offset={[-2, 2]}>
        <Button type="text" icon={<BellOutlined />} aria-label={t("layout.notifications")} />
      </Badge>
    </Popover>
  );
}
