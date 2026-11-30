import { Button, Form, Modal, Popconfirm, Space, Table, Upload, message } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, apiBlob } from "../api";

type FileRow = {
  id: string;
  name: string;
  size: number;
  content_type?: string | null;
  uploaded_by?: string | null;
  created_at_unix?: number;
};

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

function humanSize(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(1)} MB`;
}

function formatTime(unix?: number): string {
  return unix ? new Date(unix * 1000).toLocaleString() : "-";
}

export function FilesPage() {
  const { t } = useTranslation();
  const [rows, setRows] = useState<FileRow[]>([]);
  const [open, setOpen] = useState(false);
  const [form] = Form.useForm();

  const load = useCallback(async () => {
    try {
      const body = await api<{ data: FileRow[] }>("/admin/files");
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
        body: JSON.stringify({ filename: file.name, content_base64 }),
      });
      message.success(t("common.uploaded"));
      setOpen(false);
      await load();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  const download = async (row: FileRow) => {
    try {
      const blob = await apiBlob(`/admin/files/${row.id}/download`);
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = row.name;
      a.click();
      URL.revokeObjectURL(url);
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  const remove = async (id: string) => {
    try {
      await api(`/admin/files/${id}`, { method: "DELETE" });
      message.success(t("common.deleted"));
      await load();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  return (
    <div>
      <Space style={{ marginBottom: 16 }}>
        <h2 style={{ margin: 0 }}>{t("files.title")}</h2>
        <Button type="primary" onClick={() => setOpen(true)}>
          {t("common.upload")}
        </Button>
        <Button onClick={() => void load()}>{t("common.refresh")}</Button>
      </Space>
      <Table
        rowKey="id"
        dataSource={rows}
        columns={[
          { title: t("files.fileName"), dataIndex: "name", ellipsis: true },
          {
            title: t("files.size"),
            dataIndex: "size",
            render: (v: number) => humanSize(v),
          },
          { title: t("files.type"), dataIndex: "content_type" },
          { title: t("files.uploader"), dataIndex: "uploaded_by" },
          {
            title: t("common.time"),
            dataIndex: "created_at_unix",
            render: (v?: number) => formatTime(v),
          },
          {
            title: t("common.operations"),
            render: (_, row) => (
              <Space>
                <a onClick={() => void download(row)}>{t("files.download")}</a>
                <Popconfirm
                  title={t("common.confirmDelete")}
                  onConfirm={() => void remove(row.id)}
                >
                  <a style={{ color: "#cf1322" }}>{t("common.delete")}</a>
                </Popconfirm>
              </Space>
            ),
          },
        ]}
      />
      <Modal
        title={t("files.uploadTitle")}
        open={open}
        onOk={() => void upload()}
        onCancel={() => setOpen(false)}
      >
        <Form form={form} layout="vertical">
          <Form.Item
            name="file"
            label={t("files.file")}
            rules={[{ required: true }]}
            getValueFromEvent={(e) => e?.fileList?.[0]?.originFileObj}
          >
            <Upload beforeUpload={() => false} maxCount={1}>
              <Button>{t("files.chooseFile")}</Button>
            </Upload>
          </Form.Item>
        </Form>
      </Modal>
    </div>
  );
}
