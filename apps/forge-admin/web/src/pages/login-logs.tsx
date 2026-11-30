import { Button, Space, Table, Tag, message } from "antd";
import { useCallback, useEffect, useState } from "react";
import { api } from "../api";

export function LoginLogsPage() {
  const [rows, setRows] = useState<Record<string, unknown>[]>([]);
  const [loading, setLoading] = useState(false);
  const load = useCallback(async () => {
    setLoading(true);
    try {
      const body = await api<{ data: Record<string, unknown>[] }>(
        "/admin/login-logs",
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
        <h2 style={{ margin: 0 }}>登录日志</h2>
        <Button onClick={() => void load()}>刷新</Button>
      </Space>
      <Table
        rowKey={(r) => String(r.id)}
        loading={loading}
        dataSource={rows}
        columns={[
          { title: "用户名", dataIndex: "username" },
          {
            title: "结果",
            dataIndex: "success",
            render: (v: boolean) =>
              v ? <Tag color="green">成功</Tag> : <Tag color="red">失败</Tag>,
          },
          { title: "消息", dataIndex: "message" },
          { title: "入口", dataIndex: "entry" },
          { title: "时间", dataIndex: "at_unix" },
        ]}
      />
    </div>
  );
}
