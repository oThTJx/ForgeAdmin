import { ReloadOutlined } from "@ant-design/icons";
import { App, Button, Table, Tag } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AdminPage } from "../components/AdminPage";
import { AdminState } from "../components/AdminState";
import { adminApi } from "@/forge-client";

type MemberRow = {
  id: string;
  mobile?: string | null;
  nickname?: string;
  status?: string;
};

export function MembersPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [loading, setLoading] = useState(false);
  const [rows, setRows] = useState<MemberRow[]>([]);
  const [total, setTotal] = useState(0);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);
  const [loadError, setLoadError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await adminApi.members.list({
        start: (page - 1) * pageSize,
        limit: pageSize,
      });
      setRows((res.data ?? []) as MemberRow[]);
      setTotal(res.total ?? 0);
      setLoadError(null);
    } catch (e) {
      setLoadError(e instanceof Error ? e.message : String(e));
      message.error(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, [message, page, pageSize]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <AdminPage
      title={t("members.title")}
      subtitle={t("common.total", { total })}
      extra={
        <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>
          {t("common.refresh")}
        </Button>
      }
    >
      <div className="fa-card fa-table-card">
        <Table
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
          columns={[
            { title: "ID", dataIndex: "id", ellipsis: true },
            { title: t("members.mobile"), dataIndex: "mobile" },
            { title: t("members.nickname"), dataIndex: "nickname" },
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
            emptyText: (
              loadError ? (
                <AdminState
                  tone="error"
                  title={t("common.loadFailed")}
                  description={loadError}
                  action={<Button onClick={() => void load()}>{t("common.retry")}</Button>}
                />
              ) : (
                <AdminState
                  title={t("states.noRecordsTitle")}
                  description={t("states.noRecordsBody")}
                />
              )
            ),
          }}
        />
      </div>
    </AdminPage>
  );
}
