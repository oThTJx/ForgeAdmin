import { Button, Form, Input, Modal, Space, Table, message } from "antd";
import { useCallback, useEffect, useState } from "react";
import { api } from "../api";

export function JobsPage() {
  const [recent, setRecent] = useState<Record<string, unknown>[]>([]);
  const [dead, setDead] = useState<Record<string, unknown>[]>([]);
  const [open, setOpen] = useState(false);
  const [form] = Form.useForm();

  const load = useCallback(async () => {
    try {
      const body = await api<{
        data: { recent: Record<string, unknown>[]; dead_letters: unknown[] };
      }>("/admin/jobs");
      setRecent(body.data?.recent ?? []);
      setDead((body.data?.dead_letters as Record<string, unknown>[]) ?? []);
    } catch (e) {
      message.error((e as Error).message);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const enqueue = async () => {
    const values = await form.validateFields();
    let payload = {};
    try {
      payload = values.payload ? JSON.parse(values.payload) : {};
    } catch {
      message.error("payload 需为 JSON");
      return;
    }
    try {
      await api("/admin/jobs", {
        method: "POST",
        body: JSON.stringify({ name: values.name, payload }),
      });
      message.success("已入队");
      setOpen(false);
      await load();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  return (
    <div>
      <Space style={{ marginBottom: 16 }}>
        <h2 style={{ margin: 0 }}>定时任务</h2>
        <Button type="primary" onClick={() => setOpen(true)}>
          入队
        </Button>
        <Button onClick={() => void load()}>刷新</Button>
      </Space>
      <h3>最近入队</h3>
      <Table
        rowKey={(r) => String(r.id ?? JSON.stringify(r))}
        dataSource={recent}
        columns={[
          { title: "ID", dataIndex: "id" },
          { title: "名称", dataIndex: "name" },
        ]}
        pagination={false}
        style={{ marginBottom: 24 }}
      />
      <h3>死信</h3>
      <Table
        rowKey={(_, i) => String(i)}
        dataSource={dead}
        columns={[
          {
            title: "任务",
            render: (_, r) => JSON.stringify(r.envelope ?? r),
          },
          { title: "消息", dataIndex: "message" },
        ]}
        pagination={false}
      />
      <Modal title="入队任务" open={open} onOk={() => void enqueue()} onCancel={() => setOpen(false)}>
        <Form form={form} layout="vertical">
          <Form.Item name="name" label="任务名" rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="payload" label="Payload JSON">
            <Input.TextArea rows={4} placeholder="{}" />
          </Form.Item>
        </Form>
      </Modal>
    </div>
  );
}
