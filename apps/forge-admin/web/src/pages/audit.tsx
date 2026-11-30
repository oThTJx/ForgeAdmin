import { Button, Space, Table, message } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";

export function AuditPage() {
  const { t } = useTranslation();
  const [rows, setRows] = useState<Record<string, unknown>[]>([]);
  const [loading, setLoading] = useState(false);
  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await api<{ data: Record<string, unknown>[] }>(
        "/admin/audit?limit=100",
      );
      setRows(body.data ?? []);
    } catch (e) {
      message.error((e as Error).message);
    } finally {
      setLoading(false);
    }
  }, []);
  useEffect(() => {
    void load();
  }, [load]);

  return (
    <div>
      <Space style={{ marginBottom: 16 }}>
        <h2 style={{ margin: 0 }}>{t("audit.title")}</h2>
        <Button onClick={() => void load()}>{t("common.refresh")}</Button>
      </Space>
      <Table
        rowKey={(_, i) => String(i)}
        loading={loading}
        dataSource={rows}
        columns={[
          { title: t("audit.resource"), dataIndex: "resource_id" },
          { title: t("audit.action"), dataIndex: "action" },
          { title: t("audit.record"), dataIndex: "record_id" },
          { title: t("audit.actor"), dataIndex: "actor_user_id" },
          { title: t("common.time"), dataIndex: "at" },
        ]}
      />
    </div>
  );
}
