import { DownloadOutlined, ReloadOutlined } from "@ant-design/icons";
import { App, Button, Input, Space, Table, Tag } from "antd";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSearchParams } from "react-router";
import { AdminPage } from "../../../components/AdminPage";
import { AdminState } from "../../../components/AdminState";
import { adminApi } from "../../../forge-client";
import {
  listSurfaceBodyScrollY,
  listSurfaceEmptyText,
  listSurfaceSlotStyle,
} from "../../../shell/list-surface";
import { tableLoading } from "../../../shell/table-loading";
import { useAsyncResource } from "../../../shell/use-async-resource";

type DeliveryRow = {
  id: string;
  campaign_id?: string | null;
  user_id: string;
  channel: string;
  address?: string | null;
  status: string;
  error?: string | null;
  attempts: number;
  updated_at_unix: number;
};

export function MessagingDeliveriesPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [searchParams, setSearchParams] = useSearchParams();
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [campaignId, setCampaignId] = useState(searchParams.get("campaign_id") ?? "");

  const resource = useAsyncResource(
    useCallback(
      () =>
        adminApi.messagingDeliveries({
          start: (page - 1) * pageSize,
          limit: pageSize,
          campaignId: campaignId.trim() || undefined,
        }),
      [campaignId, page, pageSize],
    ),
    { data: [] as DeliveryRow[], total: 0 },
    { onError: (text) => message.error(text) },
  );
  const rows = resource.data.data ?? [];
  const total = resource.data.total ?? 0;
  const hasRows = rows.length > 0;

  const applyFilter = () => {
    setPage(1);
    const next = new URLSearchParams();
    if (campaignId.trim()) next.set("campaign_id", campaignId.trim());
    setSearchParams(next);
    if (page === 1) void resource.reload();
    else setPage(1);
  };

  const exportCsv = async () => {
    try {
      const blob = await adminApi.exportMessagingDeliveries({
        campaignId: campaignId.trim() || undefined,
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
          <Input
            allowClear
            placeholder={t("messaging.campaignIdFilter")}
            value={campaignId}
            onChange={(e) => setCampaignId(e.target.value)}
            onPressEnter={applyFilter}
            style={{ width: 240 }}
          />
          <Button onClick={applyFilter}>{t("common.searchAction")}</Button>
          <Button icon={<DownloadOutlined />} onClick={() => void exportCsv()}>
            {t("common.export")}
          </Button>
          <Button icon={<ReloadOutlined />} loading={resource.loading} onClick={() => void resource.reload()}>
            {t("common.refresh")}
          </Button>
        </Space>
      }
    >
      <div className="fa-card fa-table-card">
        <Table<DeliveryRow>
          className="fa-protable"
          rowKey="id"
          loading={tableLoading(resource.loading, hasRows)}
          dataSource={rows}
          style={listSurfaceSlotStyle(pageSize)}
          scroll={{ y: listSurfaceBodyScrollY(pageSize) }}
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
            emptyText: listSurfaceEmptyText({
              pending: resource.initialLoading && !hasRows,
              rows: pageSize,
              content: resource.error ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={resource.error}
                  action={<Button onClick={() => void resource.reload()}>{t("common.retry")}</Button>}
                />
              ) : (
                <AdminState
                  title={t("messaging.deliveriesEmptyTitle")}
                  description={t("messaging.deliveriesEmptyBody")}
                />
              ),
            }),
          }}
          columns={[
            {
              title: t("messaging.campaignId"),
              dataIndex: "campaign_id",
              width: 160,
              ellipsis: true,
              render: (v?: string | null) => v || "—",
            },
            { title: t("messaging.userId"), dataIndex: "user_id", width: 140 },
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
              render: (v?: string | null) => v || "—",
            },
            {
              title: t("messaging.status"),
              dataIndex: "status",
              width: 110,
              render: (status: string) => (
                <Tag>{t(`messaging.deliveryStatus.${status}`, { defaultValue: status })}</Tag>
              ),
            },
            {
              title: t("messaging.error"),
              dataIndex: "error",
              ellipsis: true,
              render: (v?: string | null) => v || "—",
            },
            {
              title: t("messaging.attempts"),
              dataIndex: "attempts",
              width: 90,
            },
          ]}
        />
      </div>
    </AdminPage>
  );
}
