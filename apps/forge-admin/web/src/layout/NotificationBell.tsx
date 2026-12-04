import { BellOutlined } from "@ant-design/icons";
import { timeAgo, type NotificationRow } from "@/admin";
import { App, Badge, Button, Empty, Popover, Tag, Typography } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { adminApi } from "../forge-client";

const LEVEL_COLOR: Record<string, string> = {
  success: "green",
  warning: "orange",
  info: "blue",
};

export function NotificationBell() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const navigate = useNavigate();
  const [rows, setRows] = useState<NotificationRow[]>([]);
  const [unread, setUnread] = useState(0);
  const [open, setOpen] = useState(false);

  const load = useCallback(async () => {
    try {
      const body = await adminApi.notifications(8);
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
        await adminApi.markNotificationsRead([row.id]);
      } catch {
        /* reconcile on refresh */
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
      await adminApi.markAllNotificationsRead();
      message.success(t("notifications.markAllRead"));
    } finally {
      void load();
    }
  };

  const content = (
    <div className="fa-notifications">
      <div className="fa-notifications-head">
        <Typography.Text strong>{t("layout.notifications")}</Typography.Text>
        <Button type="link" size="small" disabled={!unread} onClick={() => void readAll()}>
          {t("notifications.markAllRead")}
        </Button>
      </div>
      <div className="fa-notifications-list">
        {rows.length ? (
          rows.map((row) => (
            <button
              key={row.id}
              type="button"
              className={`fa-notification${row.read_at_unix ? " is-read" : ""}`}
              onClick={() => void openItem(row)}
            >
              <div className="fa-notification-head">
                <span className="fa-notification-title">
                  {row.level ? (
                    <Tag bordered={false} color={LEVEL_COLOR[row.level] ?? "blue"}>
                      {row.level}
                    </Tag>
                  ) : null}
                  {row.title}
                </span>
                <span className="fa-muted">{timeAgo(row.created_at_unix, i18n.language as "zh-CN" | "en-US")}</span>
              </div>
              <div className="fa-notification-body">{row.body}</div>
            </button>
          ))
        ) : (
          <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={t("notifications.empty")} />
        )}
      </div>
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
      <Badge count={unread} size="small" offset={[-4, 4]}>
        <Button
          type="text"
          icon={<BellOutlined aria-hidden="true" />}
          className="fa-header-action"
          aria-label={t("a11y.notifications")}
        />
      </Badge>
    </Popover>
  );
}
