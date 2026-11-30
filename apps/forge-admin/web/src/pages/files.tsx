import { Button, Form, Input, Modal, Space, Table, Upload, message } from "antd";
import { useCallback, useEffect, useState } from "react";
import { api } from "../api";

function fileToBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = String(reader.result ?? "");
      const i = result.indexOf(",");
      resolve(i >= 0 ? result.slice(i + 1) : result);
    };
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

export function FilesPage() {
  const [rows, setRows] = useState<Record<string, unknown>[]>([]);
  const [open, setOpen] = useState(false);
  const [form] = Form.useForm();

  const load = useCallback(async () => {
    try {
      const body = await api<{ data: Record<string, unknown>[] }>("/admin/files");
      setRows(body.data ?? []);
    } catch (e) {
      message.error((e as Error).message);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const upload = async () => {
    const values = await form.validateFields();
    const file = values.file as File;
    const content_base64 = await fileToBase64(file);
    try {
      await api("/admin/files", {
        method: "POST",
        body: JSON.stringify({
          filename: file.name,
          content_base64,
        }),
      });
      message.success("上传成功");
      setOpen(false);
      await load();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  const remove = async (name: string) => {
    try {
      await api(`/admin/files/${encodeURIComponent(name)}`, { method: "DELETE" });
      message.success("已删除");
      await load();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  return (
    <div>
      <Space style={{ marginBottom: 16 }}>
        <h2 style={{ margin: 0 }}>文件存储</h2>
        <Button type="primary" onClick={() => setOpen(true)}>
          上传
        </Button>
        <Button onClick={() => void load()}>刷新</Button>
      </Space>
      <Table
        rowKey={(r) => String(r.name)}
        dataSource={rows}
        columns={[
          { title: "文件名", dataIndex: "name" },
          { title: "大小", dataIndex: "size" },
          {
            title: "操作",
            render: (_, row) => (
              <Button danger size="small" onClick={() => void remove(String(row.name))}>
                删除
              </Button>
            ),
          },
        ]}
      />
      <Modal title="上传文件" open={open} onOk={() => void upload()} onCancel={() => setOpen(false)}>
        <Form form={form} layout="vertical">
          <Form.Item
            name="file"
            label="文件"
            rules={[{ required: true }]}
            getValueFromEvent={(e) => e?.fileList?.[0]?.originFileObj}
          >
            <Upload beforeUpload={() => false} maxCount={1}>
              <Button>选择文件</Button>
            </Upload>
          </Form.Item>
        </Form>
      </Modal>
    </div>
  );
}
