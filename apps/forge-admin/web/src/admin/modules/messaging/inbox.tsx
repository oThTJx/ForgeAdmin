import { ReloadOutlined } from "@ant-design/icons";
import { DIALOG_WIDTHS, timeAgo, type NotificationRow } from "@/admin";
import { App, Button, Form, Input, Modal, Space, Table, Tag, Typography } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { AdminPage } from "../../../components/AdminPage";
import { AdminState } from "../../../components/AdminState";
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
  const [loadError, setLoadError] = useState<string | null>(null);
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [selected, setSelected] = useState<string[]>([]);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [assignOpen, setAssignOpen] = useState(false);
  const [assignBusy, setAssignBusy] = useState(false);
  const [assignForm] = Form.useForm<{ user_id: string }>();

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.messagingInbox({
        start: (page - 1) * pageSize,
        limit: pageSize,
        unreadOnly,
      });
      setRows(body.data ?? []);
      setTotal(body.total ?? 0);
      setUnread(body.unread ?? 0);
      setSelected([]);
      setLoadError(null);
    } catch (error) {
      setLoadError((error as Error).message);
      message.error((error as Error).message);
    } finally {
      setLoading(false);
    }
  }, [message, page, pageSize, unreadOnly]);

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

  const markSelectedRead = async () => {
    if (!selected.length) return;
    try {
      await adminApi.markMessagingInboxRead(selected);
      message.success(t("messaging.markedRead"));
      await load();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const markSelectedUnread = async () => {
    if (!selected.length) return;
    try {
      await adminApi.markMessagingInboxUnread(selected);
      message.success(t("messaging.markedUnread"));
      await load();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const openAssign = () => {
    if (!selected.length) return;
    assignForm.resetFields();
    setAssignOpen(true);
  };

  const submitAssign = async () => {
    const values = await assignForm.validateFields();
    setAssignBusy(true);
    try {
      await adminApi.assignMessagingInbox(selected, values.user_id.trim());
      message.success(t("messaging.assigned"));
      setAssignOpen(false);
      await load();
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setAssignBusy(false);
    }
  };

  return (
    <>
      <AdminPage
      title={t("messaging.inboxTitle")}
      subtitle={t("messaging.inboxSub", { total, unread })}
      extra={
        <Space wrap>
          <Button
            type={unreadOnly ? "primary" : "default"}
            onClick={() => setUnreadOnly((v) => !v)}
          >
            {t("notifications.unread")}
          </Button>
          <Button disabled={!selected.length} onClick={() => void markSelectedRead()}>
            {t("messaging.markRead")}
          </Button>
          <Button disabled={!selected.length} onClick={() => void markSelectedUnread()}>
            {t("messaging.markUnread")}
          </Button>
          <Button disabled={!selected.length} onClick={openAssign}>
            {t("messaging.assign")}
          </Button>
          <Button
            disabled={!unread}
            onClick={() => {
              void adminApi.markAllMessagingInboxRead().then(() => {
                message.success(t("notifications.markAllRead"));
                void load();
              });
            }}
          >
            {t("notifications.markAllRead")}
          </Button>
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
            {t("common.refresh")}
          </Button>
        </Space>
      }
    >
      <div className="fa-card fa-table-card">
        <Table<NotificationRow>
          className="fa-protable"
          rowKey="id"
          loading={loading}
          dataSource={rows}
          rowSelection={{
            selectedRowKeys: selected,
            onChange: (keys) => setSelected(keys as string[]),
          }}
          locale={{
            emptyText: loadError ? (
              <AdminState
                tone="error"
                title={t("common.loadFailed")}
                description={loadError}
                action={<Button onClick={() => void load()}>{t("common.retry")}</Button>}
              />
            ) : (
              <AdminState
                title={t("notifications.empty")}
                description={t("messaging.inboxEmptyBody")}
              />
            ),
          }}
          pagination={{
            current: page,
            pageSize,
            total,
            showSizeChanger: true,
            onChange: (nextPage, nextPageSize) => {
              setPage(nextPageSize !== pageSize ? 1 : nextPage);
              setPageSize(nextPageSize);
            },
            showTotal: (count) => t("common.total", { total: count }),
          }}
          onRow={(row) => ({
            onClick: () => void openRow(row),
            onKeyDown: (event) => {
              if (event.key === "Enter" || event.key === " ") {
                event.preventDefault();
                void openRow(row);
              }
            },
            tabIndex: 0,
            role: "button",
            "aria-label": row.title,
            style: { cursor: "pointer" },
          })}
          columns={[
            {
              title: t("messaging.level"),
              dataIndex: "level",
              width: 100,
              render: (level: string) => (
                <Tag color={LEVEL_COLOR[level] ?? "blue"} bordered={false}>
                  {t(`messaging.levelValues.${level || "info"}`, {
                    defaultValue: level || "info",
                  })}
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
      </div>
      </AdminPage>

      <Modal
        title={t("messaging.assignTitle")}
        open={assignOpen}
        width={DIALOG_WIDTHS.smallModal}
        okText={t("messaging.assign")}
        cancelText={t("common.cancel")}
        confirmLoading={assignBusy}
        onOk={() => void submitAssign()}
        onCancel={() => setAssignOpen(false)}
        forceRender
      >
        <Form form={assignForm} layout="vertical">
          <Form.Item
            name="user_id"
            label={t("messaging.assignUserId")}
            rules={[{ required: true, whitespace: true }]}
          >
            <Input placeholder={t("messaging.assignUserId")} autoFocus />
          </Form.Item>
        </Form>
      </Modal>
    </>
  );
}
