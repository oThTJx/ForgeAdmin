import { BellOutlined } from "@ant-design/icons";
import { adminQueryKeys } from "@/core/query/keys";
import { timeAgo } from "@/core/platform/format";
import { type NotificationRow } from "@/core/platform/types";
import { App, Badge, Button, Drawer, Popover, Tag, Typography } from "antd";
import { AdminState } from "@/ui/AdminState";
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { adminApi } from "@/runtime/forge-client";
import { useTabs } from "@/runtime/tab-context";
import { useCompactLayout } from "@/ui/compact";

const LEVEL_COLOR: Record<string, string> = {
  success: "green",
  warning: "orange",
  info: "blue",
};

function realtimeWsUrl(): string {
  const proto = window.location.protocol === "https:" ? "wss" : "ws";
  const host = window.location.host;
  return `${proto}://${host}/realtime/ws`;
}

function maxSeq(rows: NotificationRow[]): number {
  let max = 0;
  for (const row of rows) {
    if (typeof row.seq === "number" && row.seq > max) max = row.seq;
  }
  return max;
}

export function NotificationBell() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const { openTab } = useTabs();
  const { compact } = useCompactLayout();
  const queryClient = useQueryClient();
  const [rows, setRows] = useState<NotificationRow[]>([]);
  const [unread, setUnread] = useState(0);
  const [open, setOpen] = useState(false);
  const wsRef = useRef<WebSocket | null>(null);
  const lastSeqRef = useRef(0);

  const applyInbox = useCallback(
    (body: { data?: NotificationRow[]; unread?: number }, mode: "replace" | "merge") => {
      const incoming = body.data ?? [];
      setRows((prev) => {
        if (mode === "replace") return incoming;
        const byId = new Map(prev.map((row) => [row.id, row]));
        for (const row of incoming) byId.set(row.id, row);
        return Array.from(byId.values()).sort((a, b) => (b.seq ?? 0) - (a.seq ?? 0)).slice(0, 8);
      });
      if (typeof body.unread === "number") setUnread(body.unread);
      const tip = maxSeq(incoming);
      if (tip > lastSeqRef.current) lastSeqRef.current = tip;
      void queryClient.invalidateQueries({
        queryKey: adminQueryKeys.messaging.unreadCount(),
      });
    },
    [queryClient],
  );

  const load = useCallback(async () => {
    try {
      const body = await adminApi.messagingInbox({ limit: 8 });
      applyInbox(body, "replace");
    } catch {
      /* the bell must never break the shell */
    }
  }, [applyInbox]);

  const catchUpAfterGap = useCallback(
    async (afterSeq: number) => {
      try {
        const body = await adminApi.messagingInbox({
          afterSeq,
          limit: 50,
        });
        applyInbox(body, "merge");
      } catch {
        await load();
      }
    },
    [applyInbox, load],
  );

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 60_000);

    let closed = false;
    let retry: number | undefined;
    const connect = () => {
      if (closed) return;
      try {
        const ws = new WebSocket(realtimeWsUrl());
        wsRef.current = ws;
        ws.onmessage = (event) => {
          let frame: { type?: string; after_seq?: number } | null = null;
          try {
            frame = JSON.parse(String(event.data)) as {
              type?: string;
              after_seq?: number;
            };
          } catch {
            frame = null;
          }
          if (frame?.type === "realtime.gap") {
            const after =
              typeof frame.after_seq === "number"
                ? frame.after_seq
                : lastSeqRef.current;
            void catchUpAfterGap(after);
            window.dispatchEvent(new Event("forge:messaging"));
            return;
          }
          void load();
          window.dispatchEvent(new Event("forge:messaging"));
        };
        ws.onclose = () => {
          wsRef.current = null;
          if (!closed) {
            retry = window.setTimeout(connect, 15_000);
          }
        };
        ws.onerror = () => {
          ws.close();
        };
      } catch {
        /* fall back to poll */
      }
    };
    connect();

    return () => {
      closed = true;
      window.clearInterval(timer);
      if (retry) window.clearTimeout(retry);
      wsRef.current?.close();
    };
  }, [catchUpAfterGap, load]);

  const openPanel = (next: boolean) => {
    setOpen(next);
    if (next) void load();
  };

  const openItem = async (row: NotificationRow) => {
    if (!row.read_at_unix) {
      try {
        await adminApi.markMessagingInboxRead([row.id]);
      } catch {
        /* reconcile on refresh */
      }
      void load();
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
          height="auto"
          className="fa-notifications-drawer fa-sheet-drawer"
          rootClassName="fa-notifications-drawer fa-sheet-drawer"
          destroyOnClose={false}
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
