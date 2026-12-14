import { DeleteOutlined, ReloadOutlined } from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import { type MessagingCategoryCount } from "@/core/http/admin-api";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { timeAgo } from "@/core/platform/format";
import { type NotificationRow } from "@/core/platform/types";
import { hasPermission } from "@/core/resources/resource-registry";
import { adminQueryKeys } from "@/core/query/keys";
import {
  App,
  AutoComplete,
  Badge,
  Button,
  Drawer,
  Form,
  Input,
  Modal,
  Space,
  Table,
  Tabs,
  Tag,
  Typography,
} from "antd";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "@/ui/AdminPage";
import { AdminState } from "@/ui/AdminState";
import { adminApi } from "@/runtime/forge-client";
import { ListSurfacePending } from "@/ui/list-surface";
import { tableLoading } from "@/runtime/table-loading";
import { useAsyncResource } from "@/runtime/use-async-resource";
import { useTabs } from "@/runtime/tab-context";

const LEVEL_COLOR: Record<string, string> = {
  success: "green",
  warning: "orange",
  info: "blue",
};

const CATEGORIES = ["system", "security", "ops", "biz", "announce"] as const;

type DetailState = NotificationRow | null;

export default function MessagingInboxPage() {
  const { t, i18n } = useTranslation();
  const { message, modal } = App.useApp();
  const { openTab } = useTabs();
  const { data: identity } = useIdentity();
  const allowManage = hasPermission(
    identity?.permissions ?? [],
    "messaging.inbox",
    "manage",
  );
  const [category, setCategory] = useState<string>("all");
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [keyword, setKeyword] = useState("");
  const [selected, setSelected] = useState<string[]>([]);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [detail, setDetail] = useState<DetailState>(null);
  const [assignOpen, setAssignOpen] = useState(false);
  const [assignBusy, setAssignBusy] = useState(false);
  const [assignForm] = Form.useForm<{ user_id: string }>();
  const [userOptions, setUserOptions] = useState<{ value: string; label: string }[]>([]);

  const resource = useAsyncResource(
    adminQueryKeys.messaging.inboxList({
      page,
      pageSize,
      unreadOnly,
      category,
      q: keyword,
    }),
    useCallback(
      () =>
        adminApi.messagingInbox({
          page,
          pageSize,
          unreadOnly,
          category: category === "all" ? undefined : category,
          q: keyword || undefined,
        }),
      [category, keyword, page, pageSize, unreadOnly],
    ),
    { data: [] as NotificationRow[], total: 0, unread: 0, categories: [] as MessagingCategoryCount[] },
    { onError: (text) => message.error(text) },
  );
  const rows = resource.data.data ?? [];
  const total = resource.data.total ?? 0;
  const unread = resource.data.unread ?? 0;
  const hasRows = rows.length > 0;
  const counts = useMemo(() => {
    const map = new Map<string, MessagingCategoryCount>();
    for (const item of resource.data.categories ?? []) map.set(item.category, item);
    return map;
  }, [resource.data.categories]);
  const allTotal = useMemo(
    () => (resource.data.categories ?? []).reduce((sum, item) => sum + item.total, 0),
    [resource.data.categories],
  );

  const categoryLabel = (key: string) =>
    t(`messaging.categoryValues.${key}`, { defaultValue: key });

  const markRead = useCallback(
    async (ids: string[]) => {
      await adminApi.markMessagingInboxRead(ids);
      await resource.reload({ silent: true });
    },
    [resource],
  );

  const reloadRef = useRef(resource.reload);
  reloadRef.current = resource.reload;
  useEffect(() => {
    const refresh = () => void reloadRef.current({ silent: true });
    window.addEventListener("forge:messaging", refresh);
    return () => window.removeEventListener("forge:messaging", refresh);
  }, []);

  const openDetail = (row: NotificationRow) => {
    setDetail(row);
    if (!row.read_at_unix) {
      void markRead([row.id]).catch(() => undefined);
      setDetail({ ...row, read_at_unix: Math.floor(Date.now() / 1000) });
    }
  };

  const markSelectedRead = async () => {
    if (!selected.length) return;
    try {
      await adminApi.markMessagingInboxRead(selected);
      message.success(t("messaging.markedRead"));
      setSelected([]);
      await resource.reload();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const markSelectedUnread = async () => {
    if (!selected.length) return;
    try {
      await adminApi.markMessagingInboxUnread(selected);
      message.success(t("messaging.markedUnread"));
      setSelected([]);
      await resource.reload();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const confirmDelete = (ids: string[]) => {
    if (!ids.length) return;
    modal.confirm({
      title: t("messaging.deleteConfirmTitle", { count: ids.length }),
      content: t("messaging.deleteConfirmBody"),
      okText: t("common.delete"),
      okButtonProps: { danger: true },
      cancelText: t("common.cancel"),
      onOk: async () => {
        try {
          await adminApi.deleteMessagingInbox(ids);
          message.success(t("messaging.deleted"));
          setSelected([]);
          if (detail && ids.includes(detail.id)) setDetail(null);
          await resource.reload();
        } catch (error) {
          message.error((error as Error).message);
          throw error;
        }
      },
    });
  };

  const confirmClearRead = () => {
    modal.confirm({
      title: t("messaging.clearReadTitle"),
      content: t("messaging.clearReadBody"),
      okText: t("messaging.clearRead"),
      okButtonProps: { danger: true },
      cancelText: t("common.cancel"),
      onOk: async () => {
        try {
          const res = await adminApi.clearReadMessagingInbox();
          message.success(t("messaging.cleared", { count: res.deleted ?? 0 }));
          if (detail?.read_at_unix) setDetail(null);
          await resource.reload();
        } catch (error) {
          message.error((error as Error).message);
          throw error;
        }
      },
    });
  };

  const searchAssignUsers = useCallback(async (term: string) => {
    try {
      const res = await adminApi.systemUsers(term);
      setUserOptions(
        (res.data ?? []).map((user) => ({ value: user.id, label: user.username })),
      );
    } catch {
      setUserOptions([]);
    }
  }, []);

  const openAssign = () => {
    if (!selected.length) return;
    assignForm.resetFields();
    void searchAssignUsers("");
    setAssignOpen(true);
  };

  const submitAssign = async () => {
    const values = await assignForm.validateFields();
    setAssignBusy(true);
    try {
      await adminApi.assignMessagingInbox(selected, values.user_id.trim());
      message.success(t("messaging.assigned"));
      setAssignOpen(false);
      setSelected([]);
      await resource.reload();
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setAssignBusy(false);
    }
  };

  const toggleDetailRead = async () => {
    if (!detail) return;
    try {
      if (detail.read_at_unix) {
        await adminApi.markMessagingInboxUnread([detail.id]);
        setDetail({ ...detail, read_at_unix: null });
        message.success(t("messaging.markedUnread"));
      } else {
        await adminApi.markMessagingInboxRead([detail.id]);
        setDetail({ ...detail, read_at_unix: Math.floor(Date.now() / 1000) });
        message.success(t("messaging.markedRead"));
      }
      await resource.reload({ silent: true });
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const tabItems = [
    {
      key: "all",
      label: (
        <span className="fa-inbox-tab">
          {t("messaging.categoryAll")}
          {unread > 0 ? <Badge count={unread} size="small" overflowCount={99} /> : null}
        </span>
      ),
    },
    ...CATEGORIES.map((key) => {
      const count = counts.get(key)?.unread ?? 0;
      return {
        key,
        label: (
          <span className="fa-inbox-tab">
            {categoryLabel(key)}
            {count > 0 ? <Badge count={count} size="small" overflowCount={99} /> : null}
          </span>
        ),
      };
    }),
  ];

  return (
    <>
      <AdminPage
        title={t("messaging.inboxTitle")}
        subtitle={
          resource.initialLoading ? (
            <span className="fa-sk-subtitle" aria-hidden />
          ) : (
            t("messaging.inboxSub", { total, unread })
          )
        }
        extra={
          <Space wrap>
            <Button
              type={unreadOnly ? "primary" : "default"}
              onClick={() => {
                setUnreadOnly((value) => !value);
                setPage(1);
              }}
            >
              {t("notifications.unread")}
            </Button>
            <Button
              disabled={!unread}
              onClick={() => {
                void adminApi.markAllMessagingInboxRead().then(async () => {
                  message.success(t("notifications.markAllRead"));
                  await resource.reload();
                });
              }}
            >
              {t("notifications.markAllRead")}
            </Button>
            {allowManage ? (
              <Button
                danger
                disabled={allTotal === 0 || allTotal === unread}
                onClick={confirmClearRead}
              >
                {t("messaging.clearRead")}
              </Button>
            ) : null}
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
          <div className="fa-inbox-toolbar">
            <Tabs
              activeKey={category}
              items={tabItems}
              onChange={(key) => {
                setCategory(key);
                setPage(1);
              }}
            />
            <Input.Search
              allowClear
              className="fa-inbox-search"
              placeholder={t("messaging.searchPlaceholder")}
              defaultValue={keyword}
              onChange={(event) => {
                if (!event.target.value) {
                  setKeyword("");
                  setPage(1);
                }
              }}
              onSearch={(value) => {
                setKeyword(value.trim());
                setPage(1);
              }}
            />
          </div>
          {selected.length ? (
            <div className="fa-inbox-bulkbar">
              <Typography.Text type="secondary">
                {t("messaging.selectedCount", { count: selected.length })}
              </Typography.Text>
              <Space wrap size={8}>
                <Button size="small" onClick={() => void markSelectedRead()}>
                  {t("messaging.markRead")}
                </Button>
                <Button size="small" onClick={() => void markSelectedUnread()}>
                  {t("messaging.markUnread")}
                </Button>
                <Button size="small" onClick={openAssign}>
                  {t("messaging.assign")}
                </Button>
                {allowManage ? (
                  <Button
                    size="small"
                    danger
                    icon={<DeleteOutlined />}
                    onClick={() => confirmDelete(selected)}
                  >
                    {t("common.delete")}
                  </Button>
                ) : null}
                <Button size="small" type="text" onClick={() => setSelected([])}>
                  {t("common.cancel")}
                </Button>
              </Space>
            </div>
          ) : null}
          <Table<NotificationRow>
            className="fa-protable"
            rowKey="id"
            loading={tableLoading(resource.loading, resource.initialLoading && !hasRows)}
            dataSource={rows}
            scroll={{ x: "max-content" }}
            rowSelection={{
              selectedRowKeys: selected,
              onChange: (keys) => setSelected(keys as string[]),
            }}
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
              onClick: () => openDetail(row),
              onKeyDown: (event) => {
                if (event.key === "Enter" || event.key === " ") {
                  event.preventDefault();
                  openDetail(row);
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
                width: 92,
                render: (level: string) => (
                  <Tag color={LEVEL_COLOR[level] ?? "blue"} variant="filled">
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
                  <span className={`fa-inbox-title${row.read_at_unix ? "" : " is-unread"}`}>
                    {!row.read_at_unix ? <span className="fa-inbox-dot" aria-hidden /> : null}
                    {title}
                  </span>
                ),
              },
              {
                title: t("messaging.category"),
                dataIndex: "category",
                width: 110,
                render: (value?: string) => (
                  <Tag variant="filled">{categoryLabel(value || "system")}</Tag>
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
                width: 150,
                render: (ts?: number) =>
                  ts ? timeAgo(ts, i18n.language as "zh-CN" | "en-US") : "—",
              },
            ]}
          />
        </div>
      </AdminPage>

      <Drawer
        open={Boolean(detail)}
        size={DIALOG_WIDTHS.compactDetail}
        title={t("messaging.detailTitle")}
        onClose={() => setDetail(null)}
        footer={
          detail ? (
            <div className="fa-inbox-detail-actions">
              {detail.link ? (
                <Button
                  type="primary"
                  onClick={() => {
                    const link = detail.link as string;
                    setDetail(null);
                    openTab(link);
                  }}
                >
                  {t("messaging.openLink")}
                </Button>
              ) : null}
              <Button onClick={() => void toggleDetailRead()}>
                {detail.read_at_unix ? t("messaging.markUnread") : t("messaging.markRead")}
              </Button>
              {allowManage ? (
                <Button type="default" danger onClick={() => confirmDelete([detail.id])}>
                  {t("common.delete")}
                </Button>
              ) : null}
            </div>
          ) : null
        }
      >
        {detail ? (
          <div className="fa-inbox-detail">
            <Typography.Title level={4}>{detail.title}</Typography.Title>
            <Space wrap size={8}>
              <Tag color={LEVEL_COLOR[detail.level ?? "info"] ?? "blue"} variant="filled">
                {t(`messaging.levelValues.${detail.level || "info"}`, {
                  defaultValue: detail.level || "info",
                })}
              </Tag>
              <Tag variant="filled">{categoryLabel(detail.category || "system")}</Tag>
              {detail.source_module ? (
                <Tag variant="filled">{detail.source_module}</Tag>
              ) : null}
            </Space>
            <Typography.Text type="secondary" className="fa-inbox-detail-meta">
              {detail.created_at_unix
                ? new Date(detail.created_at_unix * 1000).toLocaleString(i18n.language)
                : "—"}
            </Typography.Text>
            <Typography.Paragraph className="fa-inbox-detail-body">
              {detail.body}
            </Typography.Paragraph>
          </div>
        ) : null}
      </Drawer>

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
        <Form form={assignForm} layout="vertical" requiredMark="optional">
          <Form.Item
            name="user_id"
            label={t("messaging.assignUserId")}
            rules={[{ required: true, whitespace: true }]}
            extra={t("messaging.assignHint")}
          >
            <AutoComplete
              options={userOptions}
              onSearch={(value) => void searchAssignUsers(value)}
              placeholder={t("messaging.assignPlaceholder")}
              autoFocus
            />
          </Form.Item>
        </Form>
      </Modal>
    </>
  );
}
