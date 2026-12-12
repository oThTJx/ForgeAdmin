import { BellOutlined } from "@ant-design/icons";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { timeAgo } from "@/core/platform/format";
import { type NotificationRow } from "@/core/platform/types";
import { App, Badge, Button, Drawer, Popover, Tag, Typography } from "antd";
import { AdminState } from "@/ui/AdminState";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { adminApi } from "@/runtime/forge-client";
import { useMessagingUnreadCount } from "@/runtime/use-messaging-unread";
import { useTabs } from "@/runtime/tab-context";
import { useCompactLayout } from "@/ui/compact";

const LEVEL_COLOR: Record<string, string> = {
  success: "green",
  warning: "orange",
  info: "blue",
};

const INBOX_LIMIT = 8;

function realtimeWsUrl(): string {
  const proto = window.location.protocol === "https:" ? "wss" : "ws";
  const host = window.location.host;
  return `${proto}://${host}/realtime/ws`;
}

export function NotificationBell() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const { openTab } = useTabs();
  const { compact } = useCompactLayout();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);

  const inboxQuery = useQuery({
    queryKey: adminQueryKeys.messaging.inbox(INBOX_LIMIT),
    queryFn: () => adminApi.messagingInbox({ page: 1, pageSize: INBOX_LIMIT }),
    ...queryPolicy.live,
    refetchInterval: 60_000,
  });
  const rows = inboxQuery.data?.data ?? [];
  const { data: unread = 0 } = useMessagingUnreadCount();

  const refreshInbox = useCallback(() => {
    void queryClient.invalidateQueries({
      queryKey: adminQueryKeys.messaging.inbox(INBOX_LIMIT),
    });
    void queryClient.invalidateQueries({
      queryKey: adminQueryKeys.messaging.unreadCount(),
    });
    window.dispatchEvent(new Event("forge:messaging"));
  }, [queryClient]);

  useEffect(() => {
    let closed = false;
    let retry: number | undefined;
    let socket: WebSocket | null = null;
    const connect = () => {
      if (closed) return;
      try {
        const ws = new WebSocket(realtimeWsUrl());
        socket = ws;
        ws.onmessage = () => refreshInbox();
        ws.onclose = () => {
          if (!closed) retry = window.setTimeout(connect, 15_000);
        };
        ws.onerror = () => ws.close();
      } catch {
        /* fall back to the query's refetch interval */
      }
    };
    connect();

    return () => {
      closed = true;
      if (retry) window.clearTimeout(retry);
      socket?.close();
    };
  }, [refreshInbox]);

  const openPanel = (next: boolean) => {
    setOpen(next);
    if (next) void inboxQuery.refetch();
  };

  const openItem = async (row: NotificationRow) => {
    if (!row.read_at_unix) {
      try {
        await adminApi.markMessagingInboxRead([row.id]);
      } catch {
        /* reconcile on refresh */
      }
      refreshInbox();
    }
    if (row.link) {
      setOpen(false);
      openTab(row.link);
    }
  };

  const readAll = async () => {
    try {
      await adminApi.markAllMessagingInboxRead();
      message.success(t("notifications.markAllRead"));
    } finally {
      refreshInbox();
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
                      {t(`messaging.levelValues.${row.level}`, {
                        defaultValue: row.level,
                      })}
                    </Tag>
                  ) : null}
                  {row.title}
                </span>
                <span className="fa-muted">
                  {timeAgo(row.created_at_unix, i18n.language as "zh-CN" | "en-US")}
                </span>
              </div>
              <div className="fa-notification-body">{row.body}</div>
            </button>
          ))
        ) : (
          <AdminState title={t("notifications.empty")} />
        )}
      </div>
      <div className="fa-notifications-foot">
        <Button
          type="link"
          size="small"
          onClick={() => {
            setOpen(false);
            openTab("/ops/messaging/inbox");
          }}
        >
          {t("notifications.all")}
        </Button>
      </div>
    </div>
  );

  const trigger = (
    <Badge count={unread} size="small" offset={[-4, 4]}>
      <Button
        type="text"
        icon={<BellOutlined aria-hidden="true" />}
        className="fa-header-action"
        aria-label={t("a11y.notifications")}
        onClick={compact ? () => openPanel(true) : undefined}
      />
    </Badge>
  );

  if (compact) {
    return (
      <>
        {trigger}
        <Drawer
          title={t("layout.notifications")}
          placement="bottom"
          open={open}
          onClose={() => openPanel(false)}
          size="auto"
          className="fa-notifications-drawer fa-sheet-drawer"
          rootClassName="fa-notifications-drawer fa-sheet-drawer"
          destroyOnHidden={false}
        >
          {content}
        </Drawer>
      </>
    );
  }

  return (
    <Popover
      content={content}
      trigger="click"
      open={open}
      placement="bottomRight"
      arrow={false}
      onOpenChange={openPanel}
    >
      {trigger}
    </Popover>
  );
}
