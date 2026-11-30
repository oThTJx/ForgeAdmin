import { Button, Space, Table, message } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";

export function SessionsPage() {
  const { t } = useTranslation();
  const [rows, setRows] = useState<Record<string, unknown>[]>([]);
  const [loading, setLoading] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await api<{ data: Record<string, unknown>[] }>(
        "/admin/sessions",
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

  const kick = async (id: string) => {
    try {
      await api(`/admin/sessions/${id}`, { method: "DELETE" });
      message.success(t("common.kicked"));
      await load();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  return (
    <div>
      <Space style={{ marginBottom: 16 }}>
        <h2 style={{ margin: 0 }}>{t("sessions.title")}</h2>
        <Button onClick={() => void load()}>{t("common.refresh")}</Button>
      </Space>
      <Table
        rowKey={(r) => String(r.id)}
        loading={loading}
        dataSource={rows}
        columns={[
          { title: t("sessions.session"), dataIndex: "id" },
          { title: t("sessions.user"), dataIndex: "user_id" },
          { title: t("sessions.entry"), dataIndex: "entry_id" },
          { title: "perm_version", dataIndex: "perm_version" },
          {
            title: t("common.operations"),
            render: (_, row) => (
              <Button danger size="small" onClick={() => void kick(String(row.id))}>
                {t("sessions.kick")}
              </Button>
            ),
          },
        ]}
      />
    </div>
  );
}
