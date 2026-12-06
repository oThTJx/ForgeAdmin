import { DownloadOutlined, ReloadOutlined } from "@ant-design/icons";
import { App, Button, Input, Space, Table, Tag } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSearchParams } from "react-router";
import { AdminPage } from "../../../components/AdminPage";
import { AdminState } from "../../../components/AdminState";
import { adminApi } from "../../../forge-client";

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
  const [rows, setRows] = useState<DeliveryRow[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [campaignId, setCampaignId] = useState(searchParams.get("campaign_id") ?? "");

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await adminApi.messagingDeliveries({
        start: (page - 1) * pageSize,
        limit: pageSize,
        campaignId: campaignId.trim() || undefined,
      });
      setRows(body.data ?? []);
      setTotal(body.total ?? 0);
      setLoadError(null);
    } catch (error) {
      setLoadError((error as Error).message);
      message.error((error as Error).message);
    } finally {
      setLoading(false);
    }
  }, [campaignId, message, page, pageSize]);

  useEffect(() => {
    void load();
  }, [load]);

  const applyFilter = () => {
    setPage(1);
    const next = new URLSearchParams();
    if (campaignId.trim()) next.set("campaign_id", campaignId.trim());
    setSearchParams(next);
    void load();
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
      subtitle={t("messaging.deliveriesSub", { total })}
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
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
            {t("common.refresh")}
          </Button>
        </Space>
      }
    >
      <div className="fa-card fa-table-card">
        <Table<DeliveryRow>
          className="fa-protable"
          rowKey="id"
          loading={loading}
          dataSource={rows}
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
            emptyText: loadError ? (
              <AdminState
                tone="error"
                title={t("common.loadFailed")}
                description={loadError}
                action={<Button onClick={() => void load()}>{t("common.retry")}</Button>}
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
