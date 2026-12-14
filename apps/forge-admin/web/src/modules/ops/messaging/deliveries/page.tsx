import { DownloadOutlined, ReloadOutlined } from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import { type MessagingDeliveryRow, type MessagingDeliveryStats } from "@/core/http/admin-api";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { timeAgo } from "@/core/platform/format";
import { hasPermission } from "@/core/resources/resource-registry";
import { USER_SELECT_EDITOR } from "@/core/crud/presets";
import { useAsyncLabels } from "@/core/crud/use-async-labels";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { App, Button, Select, Space, Statistic, Table, Tag } from "antd";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSearchParams } from "react-router";
import { AdminPage } from "@/ui/AdminPage";
import { AdminState } from "@/ui/AdminState";
import { adminApi } from "@/runtime/forge-client";
import { ListSurfacePending } from "@/ui/list-surface";
import { tableLoading } from "@/runtime/table-loading";
import { useAsyncResource } from "@/runtime/use-async-resource";

const STATUS_VALUES = ["pending", "sending", "sent", "failed", "skipped", "uncertain"] as const;
const STATUS_COLOR: Record<string, string> = {
  pending: "processing",
  sending: "processing",
  sent: "success",
  failed: "error",
  skipped: "warning",
  uncertain: "orange",
};

export default function MessagingDeliveriesPage() {
  const { t, i18n } = useTranslation();
  const { message } = App.useApp();
  const [searchParams, setSearchParams] = useSearchParams();
  const { data: identity } = useIdentity();
  const allowRetry = hasPermission(
    identity?.permissions ?? [],
    "messaging.campaign",
    "send",
  );
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const campaignId = searchParams.get("campaign_id") ?? "";
  const [status, setStatus] = useState("");
  const [selected, setSelected] = useState<string[]>([]);

  const [campaignTerm, setCampaignTerm] = useState("");
  const [campaignQuery, setCampaignQuery] = useState("");
  useEffect(() => {
    const timer = window.setTimeout(() => setCampaignQuery(campaignTerm.trim()), 250);
    return () => window.clearTimeout(timer);
  }, [campaignTerm]);
  const campaignsQuery = useQuery({
    queryKey: adminQueryKeys.messaging.campaignOptions(campaignQuery),
    queryFn: () =>
      adminApi.messagingCampaigns({
        page: 1,
        pageSize: 50,
        q: campaignQuery || undefined,
      }),
    staleTime: queryPolicy.page.staleTime,
    gcTime: queryPolicy.page.gcTime,
    placeholderData: keepPreviousData,
  });
  const campaignTitles = useMemo(() => {
    const map = new Map<string, string>();
    for (const row of campaignsQuery.data?.data ?? []) map.set(row.id, row.title);
    return map;
  }, [campaignsQuery.data]);
  const selectedCampaign = useQuery({
    queryKey: adminQueryKeys.messaging.campaign(campaignId),
    queryFn: () => adminApi.messagingCampaign(campaignId),
    enabled: Boolean(campaignId) && !campaignTitles.has(campaignId),
    ...queryPolicy.reference,
  });
  const campaignTitle = (id: string) =>
    campaignTitles.get(id) ?? selectedCampaign.data?.data?.title ?? id;
  const campaignOptions = (campaignsQuery.data?.data ?? []).map((row) => ({
    value: row.id,
    label: row.title,
  }));

  const resource = useAsyncResource(
    adminQueryKeys.messaging.deliveries({ page, pageSize, campaignId, status }),
    useCallback(
      () =>
        adminApi.messagingDeliveries({
          page,
          pageSize,
          campaignId: campaignId || undefined,
          status: status || undefined,
        }),
      [campaignId, page, pageSize, status],
    ),
    {
      data: [] as MessagingDeliveryRow[],
      total: 0,
      stats: undefined as MessagingDeliveryStats | undefined,
    },
    { onError: (text) => message.error(text), onSuccess: () => setSelected([]) },
  );
  const rows = resource.data.data ?? [];
  const total = resource.data.total ?? 0;
  const stats = resource.data.stats;
  const hasRows = rows.length > 0;
  const userLabels = useAsyncLabels(
    USER_SELECT_EDITOR,
    rows.map((row) => row.user_id),
  );

  const applyCampaign = (value?: string) => {
    setPage(1);
    const params = new URLSearchParams();
    if (value) params.set("campaign_id", value);
    setSearchParams(params);
  };

  const exportCsv = async () => {
    try {
      const blob = await adminApi.exportMessagingDeliveries({
        campaignId: campaignId || undefined,
        status: status || undefined,
      });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = "deliveries.csv";
      a.click();
      URL.revokeObjectURL(url);
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const retryIds = async (ids: string[]) => {
    if (!ids.length) return;
    try {
      const res = await adminApi.retryMessagingDeliveries(ids);
      message.success(
        t("messaging.retryDone", {
          retried: res.data?.retried ?? 0,
          failed: res.data?.failed ?? 0,
          skipped: res.data?.skipped ?? 0,
        }),
      );
      if (res.truncated) message.warning(t("messaging.retryTruncated"));
      await resource.reload();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  const retrySelected = () => {
    const ids = rows
      .filter(
        (row) =>
          (row.status === "failed" || row.status === "uncertain") && selected.includes(row.id),
      )
      .map((row) => row.id);
    if (!ids.length) {
      message.info(t("messaging.retryNoneSelected"));
      return;
    }
    void retryIds(ids);
  };

  const retryCampaignFailed = async () => {
    if (!campaignId) return;
    try {
      const res = await adminApi.retryMessagingCampaignFailed(campaignId);
      message.success(
        t("messaging.retryDone", {
          retried: res.data?.retried ?? 0,
          failed: res.data?.failed ?? 0,
          skipped: res.data?.skipped ?? 0,
        }),
      );
      if (res.truncated) message.warning(t("messaging.retryTruncated"));
      await resource.reload();
    } catch (error) {
      message.error((error as Error).message);
    }
  };

  return (
    <AdminPage
      title={t("messaging.deliveriesTitle")}
      subtitle={
        resource.initialLoading ? (
          <span className="fa-sk-subtitle" aria-hidden />
        ) : (
          t("messaging.deliveriesSub", { total })
        )
      }
      extra={
        <Space wrap>
          <Select
            allowClear
            showSearch
            optionFilterProp="label"
            style={{ width: 240 }}
            placeholder={t("messaging.campaignFilter")}
            value={campaignId || undefined}
            filterOption={false}
            loading={campaignsQuery.isFetching}
            onSearch={setCampaignTerm}
            options={campaignOptions}
            onChange={(value) => applyCampaign(value)}
          />
          <Select
            allowClear
            style={{ width: 140 }}
            placeholder={t("messaging.statusFilter")}
            value={status || undefined}
            options={STATUS_VALUES.map((value) => ({
              value,
              label: t(`messaging.deliveryStatus.${value}`),
            }))}
            onChange={(value) => {
              setStatus(value ?? "");
              setPage(1);
            }}
          />
          {allowRetry ? (
            <Button disabled={!selected.length} onClick={retrySelected}>
              {t("messaging.retrySelected")}
            </Button>
          ) : null}
          {allowRetry ? (
            <Button
              disabled={!campaignId || (stats?.failed ?? 0) === 0}
              title={campaignId ? undefined : t("messaging.retryPickCampaign")}
              onClick={() => void retryCampaignFailed()}
            >
              {t("messaging.retryAllFailed")}
            </Button>
          ) : null}
          <Button icon={<DownloadOutlined />} onClick={() => void exportCsv()}>
            {t("common.export")}
          </Button>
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
        <div className="fa-delivery-stats">
          <Statistic title={t("messaging.statTotal")} value={stats?.total ?? 0} />
          <Statistic title={t("messaging.statSent")} value={stats?.sent ?? 0} />
          <Statistic title={t("messaging.statFailed")} value={stats?.failed ?? 0} />
          <Statistic title={t("messaging.statPending")} value={stats?.pending ?? 0} />
          <Statistic title={t("messaging.statSkipped")} value={stats?.skipped ?? 0} />
          <Statistic title={t("messaging.statUncertain")} value={stats?.uncertain ?? 0} />
        </div>
        <Table<MessagingDeliveryRow>
          className="fa-protable"
          rowKey="id"
          loading={tableLoading(resource.loading, resource.initialLoading && !hasRows)}
          dataSource={rows}
          scroll={{ x: "max-content" }}
          rowSelection={{
            selectedRowKeys: selected,
            onChange: (keys) => setSelected(keys as string[]),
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
                  title={t("messaging.deliveriesEmptyTitle")}
                  description={t("messaging.deliveriesEmptyBody")}
                />
              ),
          }}
          columns={[
            {
              title: t("messaging.campaignId"),
              dataIndex: "campaign_id",
              width: 220,
              ellipsis: true,
              render: (value?: string | null) =>
                value ? campaignTitle(value) : "—",
            },
            {
              title: t("messaging.userId"),
              dataIndex: "user_id",
              width: 180,
              ellipsis: true,
              render: (value?: string | null) =>
                value ? (userLabels.get(value) ?? value) : "—",
            },
            {
              title: t("messaging.channel"),
              dataIndex: "channel",
              width: 100,
              render: (ch: string) =>
                t(`messaging.channelValues.${ch}`, { defaultValue: ch }),
            },
            {
              title: t("messaging.address"),
              dataIndex: "address",
              ellipsis: true,
              render: (value?: string | null) => value || "—",
            },
            {
              title: t("messaging.status"),
              dataIndex: "status",
              width: 110,
              render: (value: string) => (
                <Tag color={STATUS_COLOR[value]}>
                  {t(`messaging.deliveryStatus.${value}`, { defaultValue: value })}
                </Tag>
              ),
            },
            {
              title: t("messaging.error"),
              dataIndex: "error",
              ellipsis: true,
              render: (value?: string | null) => value || "—",
            },
            { title: t("messaging.attempts"), dataIndex: "attempts", width: 90 },
            {
              title: t("common.time"),
              dataIndex: "updated_at_unix",
              width: 150,
              render: (ts?: number) =>
                ts ? timeAgo(ts, i18n.language as "zh-CN" | "en-US") : "—",
            },
            {
              title: t("common.operations"),
              key: "ops",
              width: 90,
              render: (_: unknown, row) =>
                allowRetry && (row.status === "failed" || row.status === "uncertain") ? (
                  <Button type="link" size="small" onClick={() => void retryIds([row.id])}>
                    {t("messaging.retry")}
                  </Button>
                ) : null,
            },
          ]}
        />
      </div>
    </AdminPage>
  );
}
