import { useIdentity } from "@/core/auth/identity";
import { useTenantUiPolicy } from "@/core/auth/tenant-mode";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { defaultProTableOptions } from "@/core/platform/table-ux";
import { hasPermission } from "@/core/resources/resource-registry";
import { ProTable, type ActionType, type ProColumns, type ProFormInstance } from "@ant-design/pro-components";
import { adminQueryKeys } from "@/core/query/keys";
import { useProTableCache } from "@/core/query/pro-table";
import { App, Button, Drawer, Popconfirm, Space, Tag, Typography } from "antd";
import { useCallback, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminState } from "@/ui/AdminState";
import { adminApi } from "@/runtime/forge-client";
import { ListViewBar } from "@/ui/list-views-bar";
import { useListViews } from "@/runtime/list-views";
import { ListSurfacePending } from "@/ui/list-surface";
import { tableLoading } from "@/runtime/table-loading";

type MemberRow = {
  id: string;
  tenant_id?: string;
  email?: string | null;
  mobile?: string | null;
  nickname?: string;
  avatar?: string;
  status?: string;
  last_login_at?: string | null;
  test_only?: boolean;
};

type MemberListInput = {
  page: number;
  pageSize: number;
  q?: string;
  status?: string;
};

type MemberTableParams = {
  current?: number;
  pageSize?: number;
  q?: string;
  status?: string;
};

export default function MembersPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const { data: identity } = useIdentity();
  const tenantPolicy = useTenantUiPolicy();
  const showTenant = tenantPolicy.mode === "required";
  const canUpdate = hasPermission(identity?.permissions ?? [], "member", "update");
  const actionRef = useRef<ActionType>(null);
  const searchFormRef = useRef<ProFormInstance | undefined>(undefined);
  const [pageSize, setPageSize] = useState(20);
  const [listPending, setListPending] = useState(true);
  const [hasRows, setHasRows] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [detail, setDetail] = useState<MemberRow | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [acting, setActing] = useState(false);

  const viewColumns = useMemo(
    () => [
      { key: "id", label: "ID" },
      ...(showTenant ? [{ key: "tenant_id", label: t("members.tenant") }] : []),
      { key: "mobile", label: t("members.mobile") },
      { key: "email", label: t("members.email") },
      { key: "nickname", label: t("members.nickname") },
      { key: "last_login_at", label: t("members.lastLogin") },
      { key: "status", label: t("members.status") },
    ],
    [showTenant, t],
  );
  // Custom page — no AdminResourceSpec, so saved views stay local-only.
  const listViews = useListViews("member.users", viewColumns, { remote: false });
  const selectMemberInput = useCallback(
    (params: MemberTableParams): MemberListInput => {
      const page = Number(params.current ?? 1);
      const pageSize = Number(params.pageSize ?? 20);
      const status =
        params.status != null && params.status !== ""
          ? String(params.status)
          : listViews.filters.status != null
            ? String(listViews.filters.status)
            : undefined;
      return {
        page,
        pageSize,
        q: params.q ? String(params.q) : undefined,
        status,
      };
    },
    [listViews.filters.status],
  );
  const loadMemberPage = useCallback(async (input: MemberListInput) => {
    const body = await adminApi.members.list<MemberRow>({
      page: input.page,
      pageSize: input.pageSize,
      q: input.q,
      filters: input.status ? { status: input.status } : undefined,
    });
    return { data: body.data, total: body.total };
  }, []);
  const {
    request: requestMemberPage,
    hasCached: hasCachedMemberPage,
    clearForReload: clearMemberPages,
  } = useProTableCache<MemberTableParams, MemberListInput, MemberRow>({
    keyPrefix: adminQueryKeys.members.list,
    selectInput: selectMemberInput,
    load: loadMemberPage,
  });
  const reloadMembers = useCallback(async () => {
    clearMemberPages();
    await actionRef.current?.reload();
  }, [clearMemberPages]);

  const openDetail = async (id: string) => {
    setDetailLoading(true);
    try {
      const res = await adminApi.members.get<MemberRow>(id);
      setDetail(res.data);
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
    } finally {
      setDetailLoading(false);
    }
  };

  const runAction = async (action: "enable" | "disable" | "revoke" | "test-only") => {
    if (!detail) return;
    setActing(true);
    try {
      if (action === "enable") {
        const res = await adminApi.members.enable<MemberRow>(detail.id);
        setDetail(res.data);
        message.success(t("members.enabledOk"));
      } else if (action === "disable") {
        const res = await adminApi.members.disable<MemberRow>(detail.id);
        setDetail(res.data);
        message.success(t("members.disabledOk"));
      } else if (action === "test-only") {
        const res = await adminApi.members.setTestOnly<MemberRow>(
          detail.id,
          !detail.test_only,
        );
        setDetail(res.data);
        message.success(t("members.testOnlyUpdated"));
      } else {
        await adminApi.members.revokeSessions(detail.id);
        message.success(t("members.revokeOk"));
      }
      await reloadMembers();
    } catch (e) {
      message.error(e instanceof Error ? e.message : String(e));
    } finally {
      setActing(false);
    }
  };

  const columns = useMemo<ProColumns<MemberRow>[]>(() => {
    const visible = new Set(listViews.visible);
    const defs: ProColumns<MemberRow>[] = [
      { title: t("common.search"), dataIndex: "q", hideInTable: true },
      {
        title: "ID",
        dataIndex: "id",
        ellipsis: true,
        search: false,
        hideInTable: !visible.has("id"),
      },
      ...(showTenant
        ? [
            {
              title: t("members.tenant"),
              dataIndex: "tenant_id",
              search: false,
              hideInTable: !visible.has("tenant_id"),
              render: (_: unknown, row: MemberRow) => row.tenant_id || "—",
            } satisfies ProColumns<MemberRow>,
          ]
        : []),
      {
        title: t("members.mobile"),
        dataIndex: "mobile",
        search: false,
        hideInTable: !visible.has("mobile"),
      },
      {
        title: t("members.email"),
        dataIndex: "email",
        search: false,
        hideInTable: !visible.has("email"),
      },
      {
        title: t("members.nickname"),
        dataIndex: "nickname",
        search: false,
        hideInTable: !visible.has("nickname"),
      },
      {
        title: t("members.lastLogin"),
        dataIndex: "last_login_at",
        search: false,
        hideInTable: !visible.has("last_login_at"),
        render: (_, row) => row.last_login_at || "—",
      },
      {
        title: t("members.status"),
        dataIndex: "status",
        valueType: "select",
        valueEnum: {
          active: { text: t("common.enabled") },
          disabled: { text: t("common.disabled") },
        },
        hideInTable: !visible.has("status"),
        render: (_, row) => {
          const v = row.status;
          return (
            <Tag color={v === "active" ? "success" : "default"}>
              {v === "active"
                ? t("common.enabled")
                : v === "disabled" || v === "inactive"
                  ? t("common.disabled")
                  : v}
            </Tag>
          );
        },
      },
    ];
    return defs;
  }, [listViews.visible, showTenant, t]);

  return (
    <>
      <ProTable<MemberRow>
        className="fa-protable fa-data-page fa-responsive-table"
        actionRef={actionRef}
        formRef={searchFormRef}
        rowKey="id"
        columns={columns}
        search={{ labelWidth: "auto", defaultCollapsed: true }}
        options={defaultProTableOptions({
          reload: () => {
            void reloadMembers();
          },
        })}
        cardBordered
        cardProps={{ className: "fa-data-card" }}
        scroll={{ x: "max-content" }}
        loading={tableLoading(listPending, listPending && !hasRows)}
        pagination={{
          pageSize,
          showSizeChanger: true,
          showTotal: (total) => t("common.total", { total }),
        }}
        onRow={(record) => ({
          onClick: () => void openDetail(record.id),
          style: { cursor: "pointer" },
        })}
        toolBarRender={() => [
          <ListViewBar
            key="views"
            api={listViews}
            onApply={(filters) => {
              searchFormRef.current?.setFieldsValue({ q: undefined, ...filters });
              actionRef.current?.reload();
            }}
            onReset={() => {
              searchFormRef.current?.resetFields();
              actionRef.current?.reload();
            }}
          />,
        ]}
        request={async (params) => {
          const requestParams = params as MemberTableParams;
          const input = selectMemberInput(requestParams);
          setPageSize(input.pageSize);
          try {
            if (!hasCachedMemberPage(requestParams)) setListPending(true);
            const page = await requestMemberPage(requestParams);
            const data = page.data;
            setLoadError(null);
            setHasRows(data.length > 0);
            return { data, total: page.total, success: true };
          } catch (error) {
            const text = error instanceof Error ? error.message : String(error);
            setLoadError(text);
            setHasRows(false);
            message.error(text);
            return { data: [], total: 0, success: false };
          } finally {
            setListPending(false);
          }
        }}
        locale={{
          emptyText:
            listPending && !hasRows ? (
              <ListSurfacePending />
            ) : loadError ? (
              <AdminState
                tone="error"
                title={t("common.loadFailed")}
                description={loadError}
                action={
                  <Button
                    type="primary"
                    onClick={() => {
                      setLoadError(null);
                      void reloadMembers();
                    }}
                  >
                    {t("common.retry")}
                  </Button>
                }
              />
            ) : (
              <AdminState
                title={t("members.emptyTitle")}
                description={t("members.emptyBody")}
              />
            ),
        }}
      />

      <Drawer
        title={t("members.detail")}
        open={Boolean(detail) || detailLoading}
        onClose={() => setDetail(null)}
        size={DIALOG_WIDTHS.compactDetail}
        destroyOnHidden
      >
        {detailLoading && !detail ? (
          <Typography.Text type="secondary">{t("common.loading")}</Typography.Text>
        ) : detail ? (
          <Space orientation="vertical" style={{ width: "100%" }} size="middle">
            <div>
              <Typography.Text type="secondary">ID</Typography.Text>
              <div>{detail.id}</div>
            </div>
            {showTenant ? (
              <div>
                <Typography.Text type="secondary">{t("members.tenant")}</Typography.Text>
                <div>{detail.tenant_id || "—"}</div>
              </div>
            ) : null}
            <div>
              <Typography.Text type="secondary">{t("members.mobile")}</Typography.Text>
              <div>{detail.mobile || "—"}</div>
            </div>
            <div>
              <Typography.Text type="secondary">{t("members.email")}</Typography.Text>
              <div>{detail.email || "—"}</div>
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
              {canUpdate ? (
                <Button
                  loading={acting}
                  onClick={() => void runAction("test-only")}
                >
                  {detail.test_only
                    ? t("members.clearTestOnly")
                    : t("members.markTestOnly")}
                </Button>
              ) : null}
              {canUpdate && detail.status === "active" ? (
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
              ) : canUpdate ? (
                <Button type="primary" loading={acting} onClick={() => void runAction("enable")}>
                  {t("members.enable")}
                </Button>
              ) : null}
              {canUpdate ? (
                <Popconfirm
                  title={`${t("members.revokeSessions")}?`}
                  okText={t("members.revokeSessions")}
                  okButtonProps={{ danger: true }}
                  onConfirm={() => runAction("revoke")}
                >
                  <Button loading={acting}>{t("members.revokeSessions")}</Button>
                </Popconfirm>
              ) : null}
            </Space>
          </Space>
        ) : null}
      </Drawer>
    </>
  );
}
