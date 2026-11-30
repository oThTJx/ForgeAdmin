import { Button, Space, Table, message } from "antd";
import { useCallback, useEffect, useState } from "react";
import { api } from "../api";

export function AuditPage() {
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
        <h2 style={{ margin: 0 }}>操作审计</h2>
        <Button onClick={() => void load()}>刷新</Button>
      </Space>
      <Table
        rowKey={(_, i) => String(i)}
        loading={loading}
        dataSource={rows}
        columns={[
          { title: "资源", dataIndex: "resource" },
          { title: "动作", dataIndex: "action" },
          { title: "记录", dataIndex: "record_id" },
          { title: "操作者", dataIndex: "actor_id" },
          { title: "时间", dataIndex: "at" },
        ]}
      />
    </div>
  );
}
