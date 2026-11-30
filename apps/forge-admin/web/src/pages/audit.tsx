import { Button, Input, Space, Table, message } from "antd";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";

type AuditRow = Record<string, unknown>;

export function AuditPage() {
  const { t } = useTranslation();
  const [rows, setRows] = useState<AuditRow[]>([]);
  const [loading, setLoading] = useState(false);
  const [resourceId, setResourceId] = useState("");
  const [action, setAction] = useState("");
  const [actor, setActor] = useState("");

  const query = useMemo(() => {
    const q = new URLSearchParams({ limit: "200" });
    if (resourceId.trim()) q.set("resource_id", resourceId.trim());
    if (action.trim()) q.set("action", action.trim());
    if (actor.trim()) q.set("actor_user_id", actor.trim());
    return q.toString();
  }, [resourceId, action, actor]);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await api<{ data: AuditRow[] }>(`/admin/audit?${query}`);
      setRows(body.data ?? []);
    } catch (e) {
      message.error((e as Error).message);
    } finally {
      setLoading(false);
    }
  }, [query]);

  useEffect(() => {
    void load();
  }, [load]);

  const exportJson = () => {
    const blob = new Blob([JSON.stringify(rows, null, 2)], {
      type: "application/json",
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `audit-${Date.now()}.json`;
    a.click();
    URL.revokeObjectURL(url);
  };

  const exportCsv = () => {
    const headers = [
      "id",
      "at",
      "resource_id",
      "action",
      "record_id",
      "actor_user_id",
    ];
    const lines = [
      headers.join(","),
      ...rows.map((r) =>
        headers
          .map((h) => {
            const v = r[h];
            const s = v == null ? "" : String(v);
            return `"${s.replaceAll('"', '""')}"`;
          })
          .join(","),
      ),
    ];
    const blob = new Blob([lines.join("\n")], { type: "text/csv;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `audit-${Date.now()}.csv`;
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div>
      <Space style={{ marginBottom: 16 }} wrap>
        <h2 style={{ margin: 0 }}>{t("audit.title")}</h2>
        <Input
          allowClear
          placeholder={t("audit.resource")}
          value={resourceId}
          onChange={(e) => setResourceId(e.target.value)}
          style={{ width: 160 }}
        />
        <Input
          allowClear
          placeholder={t("audit.action")}
          value={action}
          onChange={(e) => setAction(e.target.value)}
          style={{ width: 140 }}
        />
        <Input
          allowClear
          placeholder={t("audit.actor")}
          value={actor}
          onChange={(e) => setActor(e.target.value)}
          style={{ width: 140 }}
        />
        <Button type="primary" onClick={() => void load()}>
          {t("common.search")}
        </Button>
        <Button onClick={() => void load()}>{t("common.refresh")}</Button>
        <Button onClick={exportCsv}>{t("audit.exportCsv")}</Button>
        <Button onClick={exportJson}>{t("audit.exportJson")}</Button>
      </Space>
      <Table
        rowKey={(r) => String(r.id ?? JSON.stringify(r))}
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
