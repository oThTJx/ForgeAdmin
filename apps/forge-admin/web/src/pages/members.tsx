import { ReloadOutlined } from "@ant-design/icons";
import { App, Button, Drawer, Popconfirm, Space, Table, Tag, Typography } from "antd";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import { TableSkeleton } from "../components/skeletons";
import { DIALOG_WIDTHS } from "@/admin";
import { adminApi } from "@/forge-client";
import { useAsyncResource } from "../shell/use-async-resource";

type MemberRow = {
  id: string;
  mobile?: string | null;
  nickname?: string;
  avatar?: string;
  status?: string;
  last_login_at?: string | null;
};

export function MembersPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);
  const [detail, setDetail] = useState<MemberRow | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [acting, setActing] = useState(false);

  const resource = useAsyncResource(
    useCallback(
      () => adminApi.members.list({ start: (page - 1) * pageSize, limit: pageSize }),
      [page, pageSize],
    ),
    { data: [] as MemberRow[], total: 0 },
    { onError: (text) => message.error(text) },
  );
  const rows = (resource.data.data ?? []) as MemberRow[];
  const total = resource.data.total ?? 0;

  const openDetail = async (id: string) => {
    setDetailLoading(true);
    try {
      const res = await adminApi.members.get(id);
      setDetail((res.data ?? null) as MemberRow | null);
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
    } finally {
      setDetailLoading(false);
    }
  };

  const runAction = async (action: "enable" | "disable" | "revoke") => {
    if (!detail) return;
    setActing(true);
    try {
      if (action === "enable") {
        const res = await adminApi.members.enable(detail.id);
        setDetail((res.data ?? null) as MemberRow | null);
        message.success(t("members.enabledOk"));
      } else if (action === "disable") {
        const res = await adminApi.members.disable(detail.id);
        setDetail((res.data ?? null) as MemberRow | null);
        message.success(t("members.disabledOk"));
      } else {
        await adminApi.members.revokeSessions(detail.id);
        message.success(t("members.revokeOk"));
      }
      await resource.reload();
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
    } finally {
      setActing(false);
    }
  };

  return (
    <AdminPage
      title={t("members.title")}
      subtitle={
        resource.initialLoading ? (
          <span className="fa-sk-subtitle" aria-hidden />
        ) : (
          t("common.total", { total })
        )
      }
      extra={
        <Button
          icon={<ReloadOutlined />}
          loading={resource.loading}
          onClick={() => void resource.reload()}
        >
          {t("common.refresh")}
        </Button>
      }
    >
      {resource.initialLoading ? (
        <div className="fa-card fa-table-card">
          <TableSkeleton rows={8} columns={5} />
        </div>
      ) : (
      <div className="fa-card fa-table-card">
        <Table
          className="fa-protable"
          rowKey="id"
          loading={resource.loading}
          dataSource={rows}
          onRow={(record) => ({
            onClick: () => void openDetail(record.id),
            style: { cursor: "pointer" },
          })}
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
          columns={[
            { title: "ID", dataIndex: "id", ellipsis: true },
            { title: t("members.mobile"), dataIndex: "mobile" },
            { title: t("members.nickname"), dataIndex: "nickname" },
            {
              title: t("members.lastLogin"),
              dataIndex: "last_login_at",
              render: (v?: string | null) => v || "—",
            },
            {
              title: t("members.status"),
              dataIndex: "status",
              render: (v: string) => (
                <Tag color={v === "active" ? "success" : "default"}>
                  {v === "active"
                    ? t("common.enabled")
                    : v === "disabled" || v === "inactive"
                      ? t("common.disabled")
                      : v}
                </Tag>
              ),
            },
          ]}
          locale={{
            emptyText: resource.error ? (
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
                description={t("states.noRecordsBody")}
              />
            ),
          }}
        />
      </div>
      )}

      <Drawer
        title={t("members.detail")}
        open={Boolean(detail) || detailLoading}
        onClose={() => setDetail(null)}
        width={DIALOG_WIDTHS.compactDetail}
        destroyOnHidden
      >
        {detailLoading && !detail ? (
          <Typography.Text type="secondary">{t("common.loading")}</Typography.Text>
        ) : detail ? (
          <Space direction="vertical" style={{ width: "100%" }} size="middle">
            <div>
              <Typography.Text type="secondary">ID</Typography.Text>
              <div>{detail.id}</div>
            </div>
            <div>
              <Typography.Text type="secondary">{t("members.mobile")}</Typography.Text>
              <div>{detail.mobile || "—"}</div>
            </div>
            <div>
              <Typography.Text type="secondary">{t("members.nickname")}</Typography.Text>
              <div>{detail.nickname || "—"}</div>
            </div>
            <div>
              <Typography.Text type="secondary">{t("members.lastLogin")}</Typography.Text>
              <div>{detail.last_login_at || "—"}</div>
            </div>
            <div>
              <Typography.Text type="secondary">{t("members.status")}</Typography.Text>
              <div>
                <Tag color={detail.status === "active" ? "success" : "default"}>
                  {detail.status === "active" ? t("common.enabled") : t("common.disabled")}
                </Tag>
              </div>
            </div>
            <Space wrap>
              {detail.status === "active" ? (
                <Popconfirm
                  title={`${t("members.disable")}?`}
                  okText={t("members.disable")}
                  okButtonProps={{ danger: true }}
                  onConfirm={() => runAction("disable")}
                >
                  <Button danger loading={acting}>
                    {t("members.disable")}
                  </Button>
                </Popconfirm>
              ) : (
                <Button type="primary" loading={acting} onClick={() => void runAction("enable")}>
                  {t("members.enable")}
                </Button>
              )}
              <Popconfirm
                title={`${t("members.revokeSessions")}?`}
                okText={t("members.revokeSessions")}
                okButtonProps={{ danger: true }}
                onConfirm={() => runAction("revoke")}
              >
                <Button loading={acting}>{t("members.revokeSessions")}</Button>
              </Popconfirm>
            </Space>
          </Space>
        ) : null}
      </Drawer>
    </AdminPage>
  );
}
